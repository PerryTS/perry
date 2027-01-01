//! Every object an address was computed from stays named while the address is
//! needed (rule R-OWNER-WORD).
//!
//! The collector finds an object by a word of the frame that names it: the
//! boxed value or an address inside its cell (`pheap/scan.rs`, `named_as`).
//! The optimizer is free to replace `a[i - 600]` by a base outside the cell
//! and to drop everything else that led to it. The object would then be freed
//! while the loop still reads it.
//!
//! This pass runs behind every pass that rewrites addresses in the IR. It
//! sorts the 64-bit values of a function into numbers, roots (words taken from
//! memory, a call or a parameter as they are) and words derived from roots. A
//! derived word is in doubt unless it is its root plus a constant that names
//! the cell at every cell size. Behind each call that can collect on a way
//! from a root to the use of a doubtful word the pass puts a mark that reads
//! the root. The call then finds the root in a register or a spill slot.
//!
//! # Why the owner is there at every such call
//!
//! 1. A derived word is needed at a call only for a use behind it, and it is
//!    computed from its root ahead of it. So the call lies on a way from the
//!    root to the use, and the root has a mark behind it. That holds wherever
//!    the address itself is computed: a machine pass that hoists, sinks,
//!    merges or repeats that computation changes nothing. In place of the root
//!    a mark reads the word next to the address that names the object, and the
//!    root is marked up to there ([`Function::nearest`]). A mark from which
//!    another is reached is left out: the owner is live up to the other
//!    ([`Function::last`]).
//! 2. The mark stays where it is. It is an empty inline assembly with a side
//!    effect: instruction selection keeps it in its block and in the order of
//!    the calls, MachineLICM, MachineCSE and MachineSink do not move or merge
//!    it. A `FAKE_USE` has no side effect, and MachineLICM takes one of a
//!    value from outside the loop to the preheader.
//! 3. Behind those passes `owner_marks.cpp` makes a `FAKE_USE` of it. Phi
//!    removal, coalescing, splitting, spilling and allocation follow live
//!    ranges and may not drop a use; a scheduler moves nothing over a call.
//! 4. The allocator keeps the value in a register the call saves or in a slot
//!    of the frame, and the scan reads both. A value is only computed again at
//!    its use when that needs no register but the ones live there: from an
//!    unchanging word of memory that itself holds the owner.
//! 5. `RemoveLoadsIntoFakeUses` drops the reload made for a mark, never the
//!    store. The slot is given to nothing else: slots were shared out before.
//!
//! Without the machine pass (a Windows host, no optimization) the assembly
//! stays and costs that reload.
//!
//! Where roots of different paths meet in a phi, a phi of the roots is built
//! beside it, one for every type they have. The word that comes back round a
//! loop may be made of an older and a newer result of one instruction; the phi
//! then has the newer one. An address is made of one object and of numbers, so
//! this loses an owner only if that instruction gave the object first and a
//! number later.
//!
//! On the linear-memory stack (wasm) the marks are `llvm.fake.use` and run in
//! front of `stack_stores`, which stores every reference that is used behind a
//! call: with the mark that includes the root. [`drop_marks`] removes them
//! there.
//!
//! # Why the owner is made ahead of every place that reads it
//!
//! The owners of a word are ahead of the word: those of an instruction are the
//! owners of its operands, and a phi takes over an owner only if every way in
//! brings that same one. Otherwise it has a phi of owners in its own block,
//! null on a way that brings none; `undef` brings none, and there the address
//! is `undef` too, so nothing can be read through it. [`Function::nearest`]
//! goes from operand to operand and ends at a phi. A mark lies on a way from
//! the owner to a use of the word that does not pass the owner again. Were
//! there a way from the entry to the mark around the owner, it would go on to
//! the use, and the owner would not be ahead of the use. [`apply`] has LLVM
//! verify each function it changed.
//!
//! `owner_check.cpp` reads the machine code and knows nothing of this pass.

use inkwell::module::Module;
use llvm_sys::analysis::{LLVMVerifierFailureAction, LLVMVerifyFunction, LLVMVerifyModule};
use llvm_sys::core::*;
use llvm_sys::prelude::*;
use llvm_sys::target::{
    LLVMABISizeOfType, LLVMGetModuleDataLayout, LLVMPointerSize, LLVMTargetDataRef,
};
use llvm_sys::{LLVMOpcode, LLVMTypeKind};
use std::collections::{HashMap, HashSet};

use super::stack_stores::{Origin, blocks_of, constant, insts_of, may_collect, name_of, origin};

/// The calls an inline birth makes for more room, with the state first.
const REFILLS: [&str; 2] = ["js_inline_arena_slow_alloc", "js_pheap_refill"];

const LOW48: u64 = (1 << 48) - 1;
/// Offsets from the start of a cell that name it whatever its size: the
/// header, the cell, one past the smallest one.
const IN_CELL: std::ops::RangeInclusive<i64> = -8..=8;
const BIAS: i64 = perry_abi::RECEIVER_HANDLE_FLOOR as i64;
/// The tags the scan takes for a reference, upper 16 bits.
const TAGS: [u64; 3] = [0x7FFD, 0x7FFF, 0x7FFA];
/// The text of a mark in machine code; `owner_marks.cpp` looks for it.
const MARK: &std::ffi::CStr = c"${:comment} perry.owner";

/// Negative control: the module stays as it is.
fn sabotaged() -> bool {
    std::env::var("PERRY_OWNER_SABOTAGE").ok().as_deref() == Some("off")
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
enum Root {
    Value(u32),
    /// What the phi `.0` has of the root `Value(.1)`. A word that goes round a
    /// loop has one of these for every value of the function it is made of,
    /// however often it goes round.
    Join(u32, u32),
}

impl Root {
    fn base(self) -> u32 {
        let (Root::Value(base) | Root::Join(_, base)) = self;
        base
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
enum Word {
    #[default]
    Unset,
    Number,
    /// A number the allocator keeps: the sum of two is a new cell's address.
    Arena,
    Derived {
        roots: Vec<Root>,
        form: Form,
    },
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Form {
    /// Computed in a way that is not followed.
    Any,
    /// Whole words side by side.
    Lanes,
    /// The root plus `offset`. `address`: the root has no tag, or it was
    /// cleared before.
    Plus { offset: i64, address: bool },
}

fn is_tag(c: u64) -> bool {
    TAGS.iter().any(|tag| c == tag << 48)
}

fn in_cell(offset: i64) -> bool {
    IN_CELL.contains(&offset) || offset == -BIAS
}

impl Form {
    /// Whether the scan takes such a word for its object.
    fn names(self) -> bool {
        match self {
            Form::Any => false,
            Form::Lanes => true,
            Form::Plus {
                offset,
                address: true,
            } => in_cell(offset) || is_tag(offset as u64),
            Form::Plus { offset, .. } => {
                offset == 0
                    || TAGS.iter().any(|tag| {
                        in_cell(offset.wrapping_add((tag << 48) as i64))
                            // The box of a new cell, from the address of the
                            // cell or of its header.
                            || matches!((offset as u64).wrapping_sub(tag << 48), 0 | 8)
                    })
            }
        }
    }
}

impl Word {
    fn root(value: u32, address: bool) -> Self {
        Word::Derived {
            roots: vec![Root::Value(value)],
            form: Form::Plus { offset: 0, address },
        }
    }
    fn doubtful(&self) -> bool {
        matches!(self, Word::Derived { form, .. } if !form.names())
    }
    fn roots(&self) -> &[Root] {
        match self {
            Word::Derived { roots, .. } => roots,
            _ => &[],
        }
    }
    fn plus(self, by: i64) -> Self {
        match self {
            Word::Derived {
                roots,
                form: Form::Plus { offset, address },
            } => Word::Derived {
                roots,
                form: Form::Plus {
                    offset: offset.wrapping_add(by),
                    address,
                },
            },
            Word::Derived { roots, .. } => Word::Derived {
                roots,
                form: Form::Any,
            },
            other => other,
        }
    }
    /// The tag cleared.
    fn untagged(self) -> Self {
        match self {
            Word::Derived { roots, form } => Word::Derived {
                roots,
                form: match form {
                    Form::Plus { offset, address } if address || offset == 0 => Form::Plus {
                        offset,
                        address: true,
                    },
                    _ => Form::Any,
                },
            },
            other => other,
        }
    }
    fn masked(self, mask: u64) -> Self {
        if mask < 1 << 16 || mask & LOW48 == 0 {
            // No heap address is below 64 KiB; the tag alone names nothing.
            return Word::Number;
        }
        if mask & LOW48 == LOW48 && TAGS.iter().any(|tag| tag & (mask >> 48) == 0) {
            return self.untagged();
        }
        mix([self])
    }
    /// `self | c`, `self ^ c` as the value `at`.
    fn tagged(self, c: u64, at: u32) -> Self {
        let Word::Derived { roots, form } = self else {
            return self;
        };
        if !is_tag(c) {
            return Word::Derived {
                roots,
                form: Form::Any,
            };
        }
        match form {
            Form::Plus { offset, address }
                if offset == 8 || (offset == 0 && address) || form.names() =>
            {
                Word::Derived {
                    roots,
                    form: Form::Plus {
                        offset: 0,
                        address: false,
                    },
                }
            }
            // Only the start of a cell is put into a box: the box is an owner.
            _ => Word::root(at, false),
        }
    }
}

/// Computed from `parts` in a way that is not followed.
fn mix(parts: impl IntoIterator<Item = Word>) -> Word {
    let mut all: Vec<Root> = Vec::new();
    let mut none = Word::Number;
    for part in parts {
        match part {
            Word::Unset => return Word::Unset,
            Word::Number => {}
            Word::Arena => none = Word::Arena,
            Word::Derived { roots, .. } => all.extend(roots),
        }
    }
    if all.is_empty() {
        return none;
    }
    all.sort_unstable();
    all.dedup();
    Word::Derived {
        roots: all,
        form: Form::Any,
    }
}

/// Whole words side by side, or one of them.
fn lanes(parts: Vec<Word>) -> Word {
    let named = parts.iter().all(|p| !p.doubtful());
    let mut derived = parts.iter().filter(|p| matches!(p, Word::Derived { .. }));
    if let (Some(one), None, true) = (derived.next(), derived.next(), named)
        && !parts.contains(&Word::Unset)
    {
        return one.clone();
    }
    match mix(parts) {
        Word::Derived { roots, .. } if named => Word::Derived {
            roots,
            form: Form::Lanes,
        },
        other => other,
    }
}

struct Function {
    blocks: Vec<LLVMBasicBlockRef>,
    insts: Vec<Vec<LLVMValueRef>>,
    /// Block and place of each value of `words`; a parameter is ahead of all.
    at: Vec<(u32, i32)>,
    number: HashMap<LLVMValueRef, u32>,
    values: Vec<LLVMValueRef>,
    words: Vec<Word>,
    /// Values a load or store takes as its address: no box is one.
    addresses: Vec<bool>,
    joins: HashSet<u32>,
    /// Pointers to the allocator's states of this thread.
    states: HashSet<LLVMValueRef>,
    /// Place of each block in reverse post order.
    turn: Vec<u32>,
    place: HashMap<LLVMBasicBlockRef, u32>,
    pointer: u32,
    layout: LLVMTargetDataRef,
}

/// Runs on `module`; returns how many marks it made.
pub(super) fn apply(module: &Module<'_>) -> usize {
    if sabotaged() {
        return 0;
    }
    let mut marks = 0;
    // SAFETY: every value is reached from the live `module`; calls of an
    // intrinsic and phis are added, and nothing is removed.
    unsafe {
        let layout = LLVMGetModuleDataLayout(module.as_mut_ptr());
        for function in module.get_functions() {
            let function = inkwell::values::AsValueRef::as_value_ref(&function);
            if LLVMCountBasicBlocks(function) != 0 {
                marks += keep_in(module.as_mut_ptr(), function, layout);
            }
        }
    }
    marks
}

/// Removes the marks, for a back end that keeps no word of its own.
pub(super) fn drop_marks(module: &Module<'_>) {
    // SAFETY: as in `apply`; a mark has no result, so nothing uses it.
    unsafe {
        let mark = LLVMGetNamedFunction(module.as_mut_ptr(), c"llvm.fake.use".as_ptr());
        if mark.is_null() {
            return;
        }
        let mut calls = Vec::new();
        let mut at = LLVMGetFirstUse(mark);
        while !at.is_null() {
            calls.push(LLVMGetUser(at));
            at = LLVMGetNextUse(at);
        }
        calls
            .into_iter()
            .for_each(|c| LLVMInstructionEraseFromParent(c));
    }
}

unsafe fn keep_in(module: LLVMModuleRef, f: LLVMValueRef, layout: LLVMTargetDataRef) -> usize {
    unsafe {
        let blocks = blocks_of(f);
        let insts: Vec<_> = blocks.iter().map(|&b| insts_of(b)).collect();
        if !insts.iter().flatten().any(|&i| may_collect(i)) {
            return 0;
        }
        let mut this = Function {
            place: (0u32..).zip(&blocks).map(|(n, &b)| (b, n)).collect(),
            blocks,
            insts,
            at: Vec::new(),
            number: HashMap::new(),
            values: Vec::new(),
            words: Vec::new(),
            addresses: Vec::new(),
            joins: HashSet::new(),
            states: HashSet::new(),
            turn: Vec::new(),
            pointer: LLVMPointerSize(layout) * 8,
            layout,
        };
        for i in 0..LLVMCountParams(f) {
            this.enter(LLVMGetParam(f, i), (0, -1));
        }
        for b in 0..this.blocks.len() {
            for i in 0..this.insts[b].len() {
                this.enter(this.insts[b][i], (b as u32, i as i32));
            }
        }
        this.note_addresses();
        this.note_states();
        this.solve();
        if !this.words.iter().any(Word::doubtful) {
            return 0;
        }
        let wanted = this.wanted();
        let made = this.mark(module, wanted);
        // Later passes take a broken function as it is, so it stops the
        // compile here, in every build.
        if LLVMVerifyFunction(f, LLVMVerifierFailureAction::LLVMReturnStatusAction) != 0 {
            let mut why = std::ptr::null_mut();
            LLVMVerifyModule(
                module,
                LLVMVerifierFailureAction::LLVMReturnStatusAction,
                &mut why,
            );
            let text = std::ffi::CStr::from_ptr(why).to_string_lossy().into_owned();
            LLVMDisposeMessage(why);
            panic!(
                "internal error: the owner marks broke `{}`: {text}",
                name_of(f)
            );
        }
        made
    }
}

/// Where a mark goes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
enum Spot {
    /// In front of instruction `.1` of block `.0`.
    Before(u32, u32),
    /// On the way from the invoke that ends block `.0` to block `.1`.
    Edge(u32, u32),
}

impl Function {
    unsafe fn holds_a_word(&self, ty: LLVMTypeRef) -> bool {
        use LLVMTypeKind::*;
        unsafe {
            match LLVMGetTypeKind(ty) {
                LLVMIntegerTypeKind => LLVMGetIntTypeWidth(ty) >= self.pointer,
                LLVMDoubleTypeKind | LLVMPointerTypeKind => true,
                LLVMVectorTypeKind => {
                    LLVMABISizeOfType(self.layout, ty) * 8 >= u64::from(self.pointer)
                }
                LLVMArrayTypeKind => self.holds_a_word(LLVMGetElementType(ty)),
                LLVMStructTypeKind => (0..LLVMCountStructElementTypes(ty))
                    .any(|i| self.holds_a_word(LLVMStructGetTypeAtIndex(ty, i))),
                _ => false,
            }
        }
    }

    unsafe fn enter(&mut self, value: LLVMValueRef, at: (u32, i32)) {
        unsafe {
            if self.holds_a_word(LLVMTypeOf(value)) {
                self.number.insert(value, self.values.len() as u32);
                self.values.push(value);
                self.at.push(at);
                self.words.push(Word::Unset);
                self.addresses.push(false);
            }
        }
    }

    /// Follows casts from every address a load or store uses.
    unsafe fn note_addresses(&mut self) {
        use LLVMOpcode::*;
        unsafe {
            for &inst in self.insts.iter().flatten() {
                let mut at = match LLVMGetInstructionOpcode(inst) {
                    LLVMLoad => LLVMGetOperand(inst, 0),
                    LLVMStore => LLVMGetOperand(inst, 1),
                    _ => continue,
                };
                while let Some(&n) = self.number.get(&at) {
                    self.addresses[n as usize] = true;
                    if LLVMIsAInstruction(at).is_null()
                        || !matches!(
                            LLVMGetInstructionOpcode(at),
                            LLVMIntToPtr | LLVMPtrToInt | LLVMBitCast | LLVMFreeze
                        )
                    {
                        break;
                    }
                    at = LLVMGetOperand(at, 0);
                }
            }
            for (n, &value) in self.values.iter().enumerate() {
                if LLVMGetTypeKind(LLVMTypeOf(value)) == LLVMTypeKind::LLVMPointerTypeKind {
                    self.addresses[n] = true;
                }
            }
        }
    }

    fn word(&self, value: LLVMValueRef) -> Word {
        self.seen(value).clone()
    }

    /// [`Self::word`] where it is only looked at: a sum of calls has as many
    /// roots as calls, and a copy for each of them makes the pass cubic.
    fn seen(&self, value: LLVMValueRef) -> &Word {
        match self.number.get(&value) {
            Some(&n) => &self.words[n as usize],
            None => &Word::Number,
        }
    }

    fn root(&self, n: u32) -> Word {
        Word::root(n, self.addresses[n as usize])
    }

    unsafe fn solve(&mut self) {
        unsafe {
            // Reverse post order, so a round of a loop settles most words.
            let mut order = Vec::new();
            let mut seen = vec![false; self.blocks.len()];
            let mut stack = vec![(0u32, 0u32)];
            seen[0] = true;
            while let Some((b, next)) = stack.pop() {
                let end = LLVMGetBasicBlockTerminator(self.blocks[b as usize]);
                if next < LLVMGetNumSuccessors(end) {
                    stack.push((b, next + 1));
                    let to = self.place[&LLVMGetSuccessor(end, next)];
                    if !std::mem::replace(&mut seen[to as usize], true) {
                        stack.push((to, 0));
                    }
                } else {
                    order.push(b);
                }
            }
            order.reverse();
            self.turn = vec![0; self.blocks.len()];
            for (n, &b) in (0u32..).zip(&order) {
                self.turn[b as usize] = n;
            }
            for n in 0..self.values.len() {
                if self.at[n].1 < 0 {
                    self.words[n] = self.root(n as u32);
                }
            }
            let mut turns: HashMap<u32, u32> = HashMap::new();
            let mut changed = true;
            while changed {
                changed = false;
                for &b in &order {
                    for i in 0..self.insts[b as usize].len() {
                        let inst = self.insts[b as usize][i];
                        let Some(&n) = self.number.get(&inst) else {
                            continue;
                        };
                        let word = self.compute(inst, n);
                        if word != self.words[n as usize] {
                            if LLVMGetInstructionOpcode(inst) == LLVMOpcode::LLVMPHI {
                                let turn = turns.entry(n).or_default();
                                *turn += 1;
                                if *turn > 16 {
                                    self.joins.insert(n);
                                }
                            }
                            self.words[n as usize] = word;
                            changed = true;
                        }
                    }
                }
            }
        }
    }

    /// Finds the pointers to the allocator's states. Only an executable of ELF
    /// names them by `PERRY_PHEAP_STATES`; elsewhere the address comes from a
    /// call, a cache of thread-locals or a hidden parameter. However it comes,
    /// every inline birth hands it to its call for more room, and that call
    /// stays as long as the birth can run out of it.
    unsafe fn note_states(&mut self) {
        use LLVMOpcode::*;
        unsafe {
            let mut work = Vec::new();
            for &inst in self.insts.iter().flatten() {
                if !matches!(LLVMGetInstructionOpcode(inst), LLVMCall | LLVMInvoke) {
                    continue;
                }
                let callee = name_of(LLVMGetCalledValue(inst));
                if REFILLS.iter().any(|name| callee.contains(name)) {
                    work.push(LLVMGetOperand(inst, 0));
                } else if callee.contains("js_pheap_states") {
                    work.push(inst);
                }
            }
            loop {
                while let Some(mut at) = work.pop() {
                    while !LLVMIsAGetElementPtrInst(at).is_null()
                        || !LLVMIsABitCastInst(at).is_null()
                        || !LLVMIsAFreezeInst(at).is_null()
                    {
                        at = LLVMGetOperand(at, 0);
                    }
                    if !LLVMIsAConstant(at).is_null() || !self.states.insert(at) {
                        continue;
                    }
                    if !LLVMIsAPHINode(at).is_null() {
                        work.extend(
                            (0..LLVMCountIncoming(at)).map(|i| LLVMGetIncomingValue(at, i)),
                        );
                    } else if !LLVMIsASelectInst(at).is_null() {
                        work.extend([LLVMGetOperand(at, 1), LLVMGetOperand(at, 2)]);
                    }
                }
                // A phi or select of such pointers is one.
                for &inst in self.insts.iter().flatten() {
                    let ways: Vec<_> = match LLVMGetInstructionOpcode(inst) {
                        LLVMPHI => (0..LLVMCountIncoming(inst))
                            .map(|i| LLVMGetIncomingValue(inst, i))
                            .collect(),
                        LLVMSelect => vec![LLVMGetOperand(inst, 1), LLVMGetOperand(inst, 2)],
                        _ => continue,
                    };
                    if !self.states.contains(&inst)
                        && ways.iter().any(|way| self.states.contains(way))
                    {
                        work.push(inst);
                    }
                }
                if work.is_empty() {
                    return;
                }
            }
        }
    }

    /// Whether `address` lies in the allocator's state of this thread.
    unsafe fn in_allocator(&self, mut address: LLVMValueRef) -> bool {
        unsafe {
            loop {
                if self.states.contains(&address) {
                    return true;
                }
                if !LLVMIsAGlobalVariable(address).is_null() {
                    return name_of(address) == "PERRY_PHEAP_STATES";
                }
                let inner = !LLVMIsAGetElementPtrInst(address).is_null()
                    || !LLVMIsAConstantExpr(address).is_null()
                    || (!LLVMIsAIntrinsicInst(address).is_null()
                        && name_of(LLVMGetCalledValue(address))
                            .starts_with("llvm.threadlocal.address"));
                if !inner {
                    return false;
                }
                address = LLVMGetOperand(address, 0);
            }
        }
    }

    unsafe fn compute(&mut self, inst: LLVMValueRef, n: u32) -> Word {
        use LLVMOpcode::*;
        unsafe {
            let op = |i: u32| LLVMGetOperand(inst, i);
            let count = LLVMGetNumOperands(inst) as u32;
            let kind = LLVMGetInstructionOpcode(inst);
            if kind != LLVMAnd && origin(inst) == Origin::Never {
                return Word::Number;
            }
            let narrow = LLVMGetTypeKind(LLVMTypeOf(inst)) == LLVMTypeKind::LLVMVectorTypeKind
                && matches!(
                    kind,
                    LLVMAdd
                        | LLVMSub
                        | LLVMMul
                        | LLVMAnd
                        | LLVMOr
                        | LLVMXor
                        | LLVMShl
                        | LLVMLShr
                        | LLVMAShr
                )
                && LLVMABISizeOfType(self.layout, LLVMGetElementType(LLVMTypeOf(inst))) * 8
                    < u64::from(self.pointer);
            if narrow {
                return Word::Number;
            }
            match kind {
                LLVMPHI => self.phi(inst, n),
                LLVMBitCast | LLVMFreeze | LLVMIntToPtr | LLVMPtrToInt | LLVMTrunc | LLVMZExt
                | LLVMSExt => {
                    let from = op(0);
                    if !self.number.contains_key(&from) {
                        return Word::Number;
                    }
                    let word = self.word(from);
                    // The lower half of a box is the address (32-bit pointers).
                    if kind == LLVMTrunc && self.pointer == 32 {
                        word.untagged()
                    } else if kind == LLVMTrunc {
                        mix([word])
                    } else {
                        word
                    }
                }
                LLVMAdd | LLVMSub => {
                    let (a, b) = (self.word(op(0)), self.word(op(1)));
                    let minus = kind == LLVMSub;
                    if !minus && let Some(sum) = self.sum(inst, &a, &b, n) {
                        self.whole_birth(inst, &a, &b);
                        return sum;
                    }
                    let (word, c) = match (self.offset(op(1)), self.offset(op(0))) {
                        (Some(c), _) => (a, if minus { c.wrapping_neg() } else { c }),
                        (None, Some(c)) if !minus => (b, c),
                        _ => return mix([a, b]),
                    };
                    if word.doubtful() && (is_tag(c as u64) || is_tag((c as u64).wrapping_sub(8))) {
                        return self.root(n);
                    }
                    word.plus(c)
                }
                LLVMAnd => match (constant(op(1)), constant(op(0))) {
                    (Some(c), _) => self.word(op(0)).masked(self.widen(inst, c)),
                    (None, Some(c)) => self.word(op(1)).masked(self.widen(inst, c)),
                    _ => mix([self.word(op(0)), self.word(op(1))]),
                },
                LLVMOr | LLVMXor => match (constant(op(1)), constant(op(0))) {
                    (Some(c), _) => self.word(op(0)).tagged(c, n),
                    (None, Some(c)) => self.word(op(1)).tagged(c, n),
                    _ => mix([self.word(op(0)), self.word(op(1))]),
                },
                // A shifted word is no address. The one way back is the pair
                // that clears the tag.
                LLVMShl if constant(op(1)) == Some(16) => mix([self.word(op(0))]),
                LLVMShl => Word::Number,
                LLVMLShr | LLVMAShr => {
                    let from = op(0);
                    let pair = !LLVMIsAInstruction(from).is_null()
                        && LLVMGetInstructionOpcode(from) == LLVMShl;
                    if !pair {
                        Word::Number
                    } else if constant(op(1)) == Some(16)
                        && constant(LLVMGetOperand(from, 1)) == Some(16)
                    {
                        self.word(LLVMGetOperand(from, 0)).untagged()
                    } else {
                        mix([self.word(from)])
                    }
                }
                LLVMGetElementPtr => {
                    let base = self.word(op(0));
                    if count == 2
                        && let Some(sum) = self.sum(inst, &base, &self.word(op(1)), n)
                    {
                        self.whole_birth(inst, &base, &self.word(op(1)));
                        return sum;
                    }
                    let size = LLVMABISizeOfType(self.layout, LLVMGetGEPSourceElementType(inst));
                    match (count, self.offset(op(1))) {
                        (2, Some(c)) => base.plus(c.wrapping_mul(size as i64)),
                        _ => mix([base]),
                    }
                }
                LLVMSelect => lanes(vec![self.word(op(1)), self.word(op(2))]),
                LLVMInsertValue | LLVMInsertElement | LLVMShuffleVector => {
                    lanes(vec![self.word(op(0)), self.word(op(1))])
                }
                // A part of a whole that names its objects is a word of its own.
                LLVMExtractValue | LLVMExtractElement => match self.word(op(0)) {
                    word @ Word::Derived { .. } if !word.doubtful() => self.root(n),
                    word => word,
                },
                LLVMLoad => {
                    if self.in_allocator(op(0)) {
                        Word::Arena
                    } else {
                        self.root(n)
                    }
                }
                LLVMCall => {
                    let callee = LLVMGetCalledValue(inst);
                    let asm = !LLVMIsAInlineAsm(callee).is_null();
                    let intrinsic = !LLVMIsAIntrinsicInst(inst).is_null();
                    if intrinsic && name_of(callee).starts_with("llvm.threadlocal.address") {
                        return Word::Number;
                    }
                    if !asm && !intrinsic {
                        return self.root(n);
                    }
                    // It may hand on what it reads.
                    let parts: Vec<_> = (0..LLVMGetNumArgOperands(inst))
                        .map(|i| self.word(op(i)))
                        .collect();
                    if parts.iter().any(Word::doubtful) || parts.contains(&Word::Unset) {
                        mix(parts)
                    } else {
                        self.root(n)
                    }
                }
                _ => self.root(n),
            }
        }
    }

    /// `c` of the type of `inst` as a mask over a box.
    unsafe fn widen(&self, inst: LLVMValueRef, c: u64) -> u64 {
        unsafe {
            let ty = LLVMTypeOf(inst);
            let narrow = LLVMGetTypeKind(ty) == LLVMTypeKind::LLVMIntegerTypeKind
                && LLVMGetIntTypeWidth(ty) == 32;
            // The whole of a 32-bit address is what the tag's mask leaves.
            if narrow && c == u64::from(u32::MAX) {
                LOW48
            } else {
                c
            }
        }
    }

    unsafe fn offset(&self, value: LLVMValueRef) -> Option<i64> {
        unsafe {
            constant(value).map(|c| {
                if LLVMGetIntTypeWidth(LLVMTypeOf(value)) == 32 {
                    i64::from(c as u32 as i32)
                } else {
                    c as i64
                }
            })
        }
    }

    /// `a + b` as the value `n`, if it can be the address of a new cell: two
    /// words of the allocator, or two words from memory of which nothing says
    /// that they are not. Of those each can be the owner, and so can the sum.
    ///
    /// The allocator only adds to its words. One that was masked, subtracted
    /// from or put together of bits is none: the text of a short string is.
    unsafe fn sum(&self, inst: LLVMValueRef, a: &Word, b: &Word, n: u32) -> Option<Word> {
        use LLVMOpcode::*;
        let bits = |i: u32| unsafe {
            let part = LLVMGetOperand(inst, i);
            !LLVMIsAInstruction(part).is_null()
                && matches!(
                    LLVMGetInstructionOpcode(part),
                    LLVMAnd | LLVMOr | LLVMXor | LLVMSub
                )
        };
        match (a, b) {
            (Word::Arena, Word::Arena) => Some(self.root(n)),
            _ if bits(0) || bits(1) => None,
            (Word::Derived { .. } | Word::Arena, Word::Derived { .. } | Word::Arena) => {
                Some(mix([a.clone(), b.clone(), self.root(n)]))
            }
            _ => None,
        }
    }

    /// Stops the compile if `inst` adds up the address of a new cell with a
    /// constant that takes it ahead of the cell: the address of the cell
    /// itself is then not in the code, and no mark can read it.
    unsafe fn whole_birth(&self, inst: LLVMValueRef, a: &Word, b: &Word) {
        use LLVMOpcode::*;
        if *a != Word::Arena || *b != Word::Arena {
            return;
        }
        unsafe {
            for part in [LLVMGetOperand(inst, 0), LLVMGetOperand(inst, 1)] {
                if LLVMIsAInstruction(part).is_null() {
                    continue;
                }
                let by = match LLVMGetInstructionOpcode(part) {
                    LLVMAdd => self.offset(LLVMGetOperand(part, 1)),
                    LLVMSub => self.offset(LLVMGetOperand(part, 1)).map(i64::wrapping_neg),
                    LLVMGetElementPtr if LLVMGetNumOperands(part) == 2 => {
                        self.offset(LLVMGetOperand(part, 1))
                    }
                    _ => None,
                };
                if let Some(by) = by.filter(|by| *by < *IN_CELL.start()) {
                    let f = LLVMGetBasicBlockParent(LLVMGetInstructionParent(inst));
                    panic!(
                        "internal error: `{}` has the address of a new cell only with {by} added",
                        name_of(f)
                    );
                }
            }
        }
    }

    unsafe fn phi(&mut self, inst: LLVMValueRef, n: u32) -> Word {
        unsafe {
            let mut first: Option<Word> = None;
            let (mut named, mut same, mut equal, mut any) = (true, true, true, false);
            let mut arena = false;
            for i in 0..LLVMCountIncoming(inst) {
                let value = LLVMGetIncomingValue(inst, i);
                if value == inst {
                    continue;
                }
                // No owner on this way in, so that of the others is not ahead
                // of the phi: the unroller makes such phis.
                if LLVMIsUndef(value) != 0 || LLVMIsPoison(value) != 0 {
                    any = true;
                    same = false;
                    continue;
                }
                let word = self.word(value);
                match &word {
                    Word::Unset => continue,
                    Word::Number | Word::Arena => {
                        arena |= word == Word::Arena;
                        any = true;
                        same = false;
                        continue;
                    }
                    Word::Derived { .. } => any = true,
                }
                named &= !word.doubtful();
                match &first {
                    None => first = Some(word),
                    Some(one) => {
                        same &= word.roots() == one.roots();
                        equal &= word == *one;
                    }
                }
            }
            let Some(first) = first else {
                return match (any, arena) {
                    (_, true) => Word::Arena,
                    (true, false) => Word::Number,
                    _ => Word::Unset,
                };
            };
            // Final once it is one: every cycle of words runs through a phi.
            let join = self.joins.contains(&n);
            if named && !join && (!same || !equal) {
                return self.root(n);
            }
            if !same || join {
                self.joins.insert(n);
                // Those it had stay, so that the rounds end.
                let mut bases = std::collections::BTreeSet::new();
                let old = &self.words[n as usize];
                bases.extend(old.roots().iter().filter_map(|&root| match root {
                    Root::Join(phi, base) if phi == n => Some(base),
                    _ => None,
                }));
                for i in 0..LLVMCountIncoming(inst) {
                    let word = self.word(LLVMGetIncomingValue(inst, i));
                    bases.extend(word.roots().iter().map(|root| root.base()));
                }
                return Word::Derived {
                    roots: bases.into_iter().map(|base| Root::Join(n, base)).collect(),
                    form: Form::Any,
                };
            }
            if equal { first } else { mix([first]) }
        }
    }

    /// Every owner that a use of a doubtful word needs, by the places of the
    /// marks: behind the calls that can collect on the ways from the owner to
    /// the use.
    unsafe fn wanted(&self) -> Vec<(Spot, Root)> {
        use LLVMOpcode::*;
        unsafe {
            let calls: Vec<Vec<u32>> = self
                .insts
                .iter()
                .map(|all| {
                    (0u32..)
                        .zip(all)
                        .filter(|&(_, &i)| may_collect(i))
                        .map(|(n, _)| n)
                        .collect()
                })
                .collect();
            let mut before: Vec<Vec<u32>> = vec![Vec::new(); self.blocks.len()];
            for (b, &block) in (0u32..).zip(&self.blocks) {
                let end = LLVMGetBasicBlockTerminator(block);
                for i in 0..LLVMGetNumSuccessors(end) {
                    before[self.place[&LLVMGetSuccessor(end, i)] as usize].push(b);
                }
            }
            // By owner: the last use in a block, and the marks known so far.
            let mut uses: HashMap<Root, HashMap<u32, u32>> = HashMap::new();
            let mut spots: HashMap<Root, HashSet<Spot>> = HashMap::new();
            let mut need = |value: LLVMValueRef, b: u32, at: u32, over: Option<Spot>| {
                for &root in self.seen(value).roots() {
                    let owner = self.nearest(value, root);
                    let mut note = |owner: Root, b: u32, at: u32| {
                        let last = uses.entry(owner).or_default().entry(b).or_insert(at);
                        *last = (*last).max(at);
                    };
                    note(owner, b, at);
                    // Ahead of `owner` its root is what a call has to find.
                    if let (Root::Value(n), true) = (owner, owner != root) {
                        let (b, at) = self.at[n as usize];
                        note(root, b, at as u32);
                    }
                    if let Some(spot) = over {
                        spots.entry(owner).or_default().insert(spot);
                    }
                }
            };
            for (b, all) in (0u32..).zip(&self.insts) {
                for (i, &inst) in (0u32..).zip(all) {
                    if LLVMGetInstructionOpcode(inst) == LLVMPHI {
                        // A phi reads on the way into its block.
                        for n in 0..LLVMCountIncoming(inst) {
                            let value = LLVMGetIncomingValue(inst, n);
                            if self.seen(value).doubtful() {
                                let from = self.place[&LLVMGetIncomingBlock(inst, n)];
                                let end = self.insts[from as usize].len() as u32 - 1;
                                let over = calls[from as usize].last() == Some(&end);
                                need(value, from, end, over.then_some(Spot::Edge(from, b)));
                            }
                        }
                        continue;
                    }
                    let own = self.seen(inst);
                    let collects = calls[b as usize].binary_search(&i).is_ok();
                    for o in 0..LLVMGetNumOperands(inst) as u32 {
                        let value = LLVMGetOperand(inst, o);
                        let read = self.seen(value);
                        // Address arithmetic: the uses of its result count.
                        if !read.doubtful() || (own.doubtful() && own.roots() == read.roots()) {
                            continue;
                        }
                        // An argument: the callee has it, the caller its owner.
                        let over = if !collects {
                            None
                        } else if LLVMGetInstructionOpcode(inst) == LLVMInvoke {
                            let to = self.place[&LLVMGetNormalDest(inst)];
                            Some(Spot::Edge(b, to))
                        } else if LLVMGetTailCallKind(inst) == MUST_TAIL {
                            None
                        } else {
                            Some(Spot::Before(b, i + 1))
                        };
                        need(value, b, i, over);
                    }
                }
            }
            let mut result = Vec::new();
            for (owner, uses) in uses {
                let mut spots = spots.remove(&owner).unwrap_or_default();
                self.behind_calls(owner, &uses, &calls, &before, &mut spots);
                let last = self.last(owner, spots, &before);
                result.extend(last.into_iter().map(|spot| (spot, owner)));
            }
            // The same module for the same input.
            result.sort_unstable();
            result
        }
    }

    /// Adds the places behind the calls that can collect on a way from `owner`
    /// to one of `uses`, the last one of each block. `owner` is made ahead of every way to a use,
    /// so it is ahead of each of these places too.
    unsafe fn behind_calls(
        &self,
        owner: Root,
        uses: &HashMap<u32, u32>,
        calls: &[Vec<u32>],
        before: &[Vec<u32>],
        spots: &mut HashSet<Spot>,
    ) {
        let (Root::Value(n) | Root::Join(n, _)) = owner;
        let (home, made) = self.at[n as usize];
        // The last call of a stretch: `last` drops every mark ahead of another
        // in one block.
        let mut within = |b: u32, low: i32, high: u32| {
            let calls = &calls[b as usize];
            let behind = calls.partition_point(|&c| c < high);
            if let Some(&c) = calls[..behind].last()
                && i64::from(c) > i64::from(low)
            {
                spots.insert(Spot::Before(b, c + 1));
            }
        };
        // Blocks the owner is needed at the start of.
        let mut work = Vec::new();
        for (&b, &at) in uses {
            if b == home && i64::from(made) < i64::from(at) {
                within(b, made, at);
            } else {
                within(b, -1, at);
                work.push(b);
            }
        }
        let mut ends = HashSet::new();
        let mut fronts = Vec::new();
        let mut started: HashSet<u32> = work.iter().copied().collect();
        while let Some(block) = work.pop() {
            for &p in &before[block as usize] {
                let end = self.insts[p as usize].len() as u32 - 1;
                let after = p != home || i64::from(end) > i64::from(made);
                if after && calls[p as usize].last() == Some(&end) {
                    fronts.push(block);
                }
                if ends.insert(p) {
                    if p == home {
                        within(p, made, end);
                    } else {
                        within(p, -1, end);
                        if started.insert(p) {
                            work.push(p);
                        }
                    }
                }
            }
        }
        for b in fronts {
            spots.insert(Spot::Before(b, unsafe { self.front(b) }));
        }
    }

    /// The first place of block `b` a mark can go to.
    unsafe fn front(&self, b: u32) -> u32 {
        use LLVMOpcode::*;
        let all = &self.insts[b as usize];
        let ahead = |&&i: &&LLVMValueRef| unsafe {
            matches!(
                LLVMGetInstructionOpcode(i),
                LLVMPHI | LLVMLandingPad | LLVMCatchPad | LLVMCleanupPad
            )
        };
        all.iter().take_while(ahead).count() as u32
    }

    /// The word nearest to the doubtful `value` that names the object of
    /// `root` and is made of `root` in steps that all do. The code reads the
    /// object through it, so it costs less than the box. A call between the
    /// two finds the root or one of those steps: what the mark still needs.
    unsafe fn nearest(&self, value: LLVMValueRef, root: Root) -> Root {
        use LLVMOpcode::*;
        let Root::Value(start) = root else {
            return root;
        };
        let start = self.values[start as usize];
        let mut found = None;
        let mut at = value;
        for _ in 0..32 {
            if at == start {
                return found.unwrap_or(root);
            }
            let names = match self.seen(at) {
                word @ Word::Derived { .. } if word.roots() == [root] => !word.doubtful(),
                _ => return root,
            };
            unsafe {
                if LLVMIsAInstruction(at).is_null() {
                    return root;
                }
                let next = match LLVMGetInstructionOpcode(at) {
                    LLVMBitCast | LLVMFreeze | LLVMIntToPtr | LLVMPtrToInt | LLVMGetElementPtr => 0,
                    LLVMAdd | LLVMSub | LLVMAnd | LLVMOr | LLVMXor => {
                        u32::from(!self.seen(LLVMGetOperand(at, 0)).roots().contains(&root))
                    }
                    _ => return root,
                };
                if names && found.is_none() {
                    found = self.number.get(&at).map(|&n| Root::Value(n));
                } else if !names && found.is_some() {
                    return root;
                }
                at = LLVMGetOperand(at, next);
            }
        }
        root
    }

    /// Those of `spots` from which no other is reached before `owner` is made
    /// anew. A mark keeps the owner live on every way that leads to it, so one
    /// ahead of another does nothing.
    fn last(&self, owner: Root, spots: HashSet<Spot>, before: &[Vec<u32>]) -> Vec<Spot> {
        let (Root::Value(n) | Root::Join(n, _)) = owner;
        let home = self.at[n as usize].0;
        // The latest first; an edge is behind its block.
        let mut spots: Vec<Spot> = spots.into_iter().collect();
        spots.sort_unstable_by_key(|&spot| {
            std::cmp::Reverse(match spot {
                Spot::Before(b, i) => (self.turn[b as usize], i, 0),
                Spot::Edge(b, to) => (self.turn[b as usize], u32::MAX, to),
            })
        });
        // Blocks from whose end a kept mark is reached, and those with one.
        let (mut ahead, mut within) = (HashSet::new(), HashSet::new());
        let mut kept = Vec::new();
        for spot in spots {
            let covered = match spot {
                Spot::Before(b, _) => ahead.contains(&b) || within.contains(&b),
                Spot::Edge(_, to) => to != home && (within.contains(&to) || ahead.contains(&to)),
            };
            if covered {
                continue;
            }
            kept.push(spot);
            let (Spot::Before(b, _) | Spot::Edge(b, _)) = spot;
            let new = match spot {
                Spot::Before(..) => within.insert(b),
                Spot::Edge(..) => ahead.insert(b),
            };
            let mut work = Vec::new();
            if new && b != home {
                work.push(b);
            }
            while let Some(b) = work.pop() {
                for &p in &before[b as usize] {
                    if ahead.insert(p) && p != home {
                        work.push(p);
                    }
                }
            }
        }
        kept
    }

    /// What `root` is on each way into its phi, with the block of that way.
    unsafe fn incoming(&self, root: Root) -> Vec<(LLVMBasicBlockRef, Option<Root>)> {
        let Root::Join(join, base) = root else {
            return Vec::new();
        };
        unsafe {
            let phi = self.values[join as usize];
            (0..LLVMCountIncoming(phi))
                .map(|i| {
                    let word = self.word(LLVMGetIncomingValue(phi, i));
                    let of = |&&root: &&Root| root.base() == base;
                    // The value itself is newer than what a phi has of it.
                    let newest = word
                        .roots()
                        .iter()
                        .filter(of)
                        .min_by_key(|&&root| match root {
                            Root::Value(_) => 0,
                            Root::Join(phi, _) if phi != join => 1,
                            Root::Join(..) => 2,
                        });
                    (LLVMGetIncomingBlock(phi, i), newest.copied())
                })
                .collect()
        }
    }

    /// An empty assembly that reads `value`, word by word. `owner_marks.cpp`
    /// makes a `FAKE_USE` of it behind the passes that move machine code.
    unsafe fn hold(&self, module: LLVMModuleRef, builder: LLVMBuilderRef, value: LLVMValueRef) {
        use LLVMTypeKind::*;
        unsafe {
            let context = LLVMGetModuleContext(module);
            let ty = LLVMTypeOf(value);
            let bits = |ty| LLVMABISizeOfType(self.layout, ty) * 8;
            let register = match LLVMGetTypeKind(ty) {
                LLVMIntegerTypeKind | LLVMPointerTypeKind if bits(ty) == 64 => c"r",
                LLVMDoubleTypeKind | LLVMVectorTypeKind if bits(ty) <= 128 => {
                    let triple = std::ffi::CStr::from_ptr(LLVMGetTarget(module));
                    if triple.to_bytes().starts_with(b"x86_64") {
                        c"x"
                    } else {
                        c"w"
                    }
                }
                LLVMIntegerTypeKind => {
                    let parts = (bits(ty) / 64) as u32;
                    let lanes = LLVMVectorType(LLVMInt64TypeInContext(context), parts);
                    let lanes = LLVMBuildBitCast(builder, value, lanes, c"".as_ptr());
                    return self.hold(module, builder, lanes);
                }
                LLVMVectorTypeKind => {
                    let index = LLVMInt32TypeInContext(context);
                    for i in 0..LLVMGetVectorSize(ty) {
                        let at = LLVMConstInt(index, i.into(), 0);
                        let part = LLVMBuildExtractElement(builder, value, at, c"".as_ptr());
                        if self.holds_a_word(LLVMTypeOf(part)) {
                            self.hold(module, builder, part);
                        }
                    }
                    return;
                }
                kind => {
                    let count = match kind {
                        LLVMStructTypeKind => LLVMCountStructElementTypes(ty),
                        LLVMArrayTypeKind => LLVMGetArrayLength2(ty) as u32,
                        _ => 0,
                    };
                    for i in 0..count {
                        let part = LLVMBuildExtractValue(builder, value, i, c"".as_ptr());
                        if self.holds_a_word(LLVMTypeOf(part)) {
                            self.hold(module, builder, part);
                        }
                    }
                    return;
                }
            };
            let (text, register) = (MARK.to_bytes(), register.to_bytes());
            let ty = LLVMFunctionType(LLVMVoidTypeInContext(context), &mut { ty }, 1, 0);
            let mark = LLVMGetInlineAsm(
                ty,
                text.as_ptr().cast(),
                text.len(),
                register.as_ptr().cast(),
                register.len(),
                1,
                0,
                llvm_sys::LLVMInlineAsmDialect::LLVMInlineAsmDialectATT,
                0,
            );
            LLVMBuildCall2(builder, ty, mark, &mut { value }, 1, c"".as_ptr());
        }
    }

    unsafe fn mark(&self, module: LLVMModuleRef, wanted: Vec<(Spot, Root)>) -> usize {
        unsafe {
            if wanted.is_empty() {
                return 0;
            }
            let context = LLVMGetModuleContext(module);
            let builder = LLVMCreateBuilderInContext(context);
            let mut owners = Owners {
                function: self,
                builder,
                single: Owners::find_single(self),
                groups: HashMap::new(),
                types: HashMap::new(),
                phis: HashMap::new(),
            };
            let id = LLVMLookupIntrinsicID(c"llvm.fake.use".as_ptr(), 13);
            let mark = LLVMGetIntrinsicDeclaration(module, id, std::ptr::null_mut(), 0);
            let ty = LLVMIntrinsicGetType(context, id, std::ptr::null_mut(), 0);
            let mut made = 0;
            let mut done = HashSet::new();
            for (spot, root) in wanted {
                for owner in owners.of(root) {
                    if !done.insert((spot, owner)) {
                        continue;
                    }
                    let mut value = owner;
                    match spot {
                        Spot::Before(b, i) => {
                            LLVMPositionBuilderBefore(builder, self.insts[b as usize][i as usize]);
                        }
                        Spot::Edge(b, to) => {
                            let from = self.blocks[b as usize];
                            let body = self.insts[to as usize][self.front(to) as usize];
                            let to = self.blocks[to as usize];
                            // The root need not reach the block on its other
                            // ways: a phi has it on this one.
                            LLVMPositionBuilderBefore(builder, LLVMGetFirstInstruction(to));
                            let phi = LLVMBuildPhi(builder, LLVMTypeOf(owner), c"owner".as_ptr());
                            for p in predecessors(to) {
                                let mut incoming = if p == from {
                                    owner
                                } else {
                                    LLVMConstNull(LLVMTypeOf(owner))
                                };
                                LLVMAddIncoming(phi, &mut incoming, &mut { p }, 1);
                            }
                            value = phi;
                            LLVMPositionBuilderBefore(builder, body);
                        }
                    }
                    if self.pointer == 32 {
                        LLVMBuildCall2(builder, ty, mark, &mut value, 1, c"".as_ptr());
                    } else {
                        self.hold(module, builder, value);
                    }
                    made += 1;
                }
            }
            LLVMDisposeBuilder(builder);
            made
        }
    }
}

const MUST_TAIL: llvm_sys::LLVMTailCallKind = llvm_sys::LLVMTailCallKind::LLVMTailCallKindMustTail;

/// The blocks a control-flow edge comes from, once for every edge.
unsafe fn predecessors(block: LLVMBasicBlockRef) -> Vec<LLVMBasicBlockRef> {
    unsafe {
        let mut from = Vec::new();
        let mut at = LLVMGetFirstUse(LLVMBasicBlockAsValue(block));
        while !at.is_null() {
            let user = LLVMGetUser(at);
            if !LLVMIsATerminatorInst(user).is_null() {
                from.push(LLVMGetInstructionParent(user));
            }
            at = LLVMGetNextUse(at);
        }
        from
    }
}

/// The values that stand for a root.
struct Owners<'a> {
    function: &'a Function,
    builder: LLVMBuilderRef,
    /// The phis whose owners one phi can hold: every way in brings one.
    single: HashSet<u32>,
    /// By phi: its bases, in groups that one phi of owners can hold.
    groups: HashMap<u32, Vec<Vec<u32>>>,
    types: HashMap<Root, Vec<LLVMTypeRef>>,
    phis: HashMap<(Root, LLVMTypeRef), LLVMValueRef>,
}

impl Owners<'_> {
    /// Finds `single`: all of them at first, and none goes but by a way that
    /// brings two owners.
    unsafe fn find_single(function: &Function) -> HashSet<u32> {
        let mut single = function.joins.clone();
        loop {
            let split: Vec<u32> = single
                .iter()
                .copied()
                .filter(|&join| unsafe {
                    let phi = function.values[join as usize];
                    (0..LLVMCountIncoming(phi)).any(|i| {
                        let word = function.word(LLVMGetIncomingValue(phi, i));
                        let mut from = word.roots().iter().map(|&root| match root {
                            Root::Join(phi, _) if single.contains(&phi) => Root::Join(phi, 0),
                            other => other,
                        });
                        let first = from.next();
                        from.any(|other| Some(other) != first)
                    })
                })
                .collect();
            if split.is_empty() {
                return single;
            }
            split.iter().for_each(|join| {
                single.remove(join);
            });
        }
    }

    /// The root that stands for the whole group of `root`. Two bases share a
    /// phi when no way into it brings both.
    unsafe fn leader(&mut self, root: Root) -> Root {
        let Root::Join(join, base) = root else {
            return root;
        };
        let (function, single) = (self.function, &self.single);
        let groups = self.groups.entry(join).or_insert_with(|| {
            if single.contains(&join) {
                let roots = function.words[join as usize].roots();
                return vec![roots.iter().map(|root| root.base()).collect()];
            }
            let mut groups: Vec<(Vec<u32>, Vec<Option<Root>>)> = Vec::new();
            for root in function.words[join as usize].roots() {
                let ways: Vec<_> = unsafe { function.incoming(*root) }
                    .into_iter()
                    .map(|(_, root)| match root {
                        Some(Root::Join(phi, _)) if phi == join || single.contains(&phi) => {
                            Some(Root::Join(phi, u32::MAX))
                        }
                        other => other,
                    })
                    .collect();
                let fits = groups.iter_mut().find(|(_, taken)| {
                    let mut both = taken.iter().zip(&ways);
                    both.all(|(a, b)| a.is_none() || b.is_none() || a == b)
                });
                match fits {
                    Some((bases, taken)) => {
                        bases.push(root.base());
                        for (a, b) in taken.iter_mut().zip(ways) {
                            *a = a.or(b);
                        }
                    }
                    None => groups.push((vec![root.base()], ways)),
                }
            }
            groups.into_iter().map(|(bases, _)| bases).collect()
        });
        let group = groups.iter().find(|bases| bases.contains(&base));
        Root::Join(join, group.map_or(base, |bases| bases[0]))
    }

    /// What the group of `leader` is on each way into its phi.
    unsafe fn incoming(&mut self, leader: Root) -> Vec<(LLVMBasicBlockRef, Option<Root>)> {
        let Root::Join(join, base) = leader else {
            return Vec::new();
        };
        let group = self.groups[&join].iter().find(|bases| bases[0] == base);
        let mut ways: Vec<(LLVMBasicBlockRef, Option<Root>)> = Vec::new();
        for &base in group.expect("a leader") {
            let more = unsafe { self.function.incoming(Root::Join(join, base)) };
            if ways.is_empty() {
                ways = more;
            } else {
                for (way, (_, root)) in ways.iter_mut().zip(more) {
                    way.1 = way.1.or(root);
                }
            }
        }
        for way in &mut ways {
            if let Some(root) = way.1 {
                way.1 = Some(unsafe { self.leader(root) });
            }
        }
        ways
    }

    /// The types of the roots that reach the group of `leader` through phis.
    unsafe fn types_of(&mut self, leader: Root) -> Vec<LLVMTypeRef> {
        if let Some(types) = self.types.get(&leader) {
            return types.clone();
        }
        unsafe {
            let mut types = Vec::new();
            let mut seen = HashSet::from([leader]);
            let mut work = vec![leader];
            while let Some(root) = work.pop() {
                match root {
                    Root::Value(n) => {
                        let ty = LLVMTypeOf(self.function.values[n as usize]);
                        if !types.contains(&ty) {
                            types.push(ty);
                        }
                    }
                    Root::Join(..) => {
                        for (_, root) in self.incoming(root) {
                            if let Some(root) = root.filter(|&r| seen.insert(r)) {
                                work.push(root);
                            }
                        }
                    }
                }
            }
            self.types.insert(leader, types.clone());
            types
        }
    }

    unsafe fn of(&mut self, root: Root) -> Vec<LLVMValueRef> {
        unsafe {
            let leader = self.leader(root);
            self.types_of(leader)
                .into_iter()
                .map(|ty| self.typed(leader, ty))
                .collect()
        }
    }

    unsafe fn typed(&mut self, leader: Root, ty: LLVMTypeRef) -> LLVMValueRef {
        unsafe {
            let n = match leader {
                Root::Join(n, _) => n,
                Root::Value(n) => {
                    let value = self.function.values[n as usize];
                    return if LLVMTypeOf(value) == ty {
                        value
                    } else {
                        LLVMConstNull(ty)
                    };
                }
            };
            if let Some(&phi) = self.phis.get(&(leader, ty)) {
                return phi;
            }
            LLVMPositionBuilderBefore(self.builder, self.function.values[n as usize]);
            let phi = LLVMBuildPhi(self.builder, ty, c"owner".as_ptr());
            self.phis.insert((leader, ty), phi);
            for (from, incoming) in self.incoming(leader) {
                let mut value = match incoming {
                    Some(incoming) if self.types_of(incoming).contains(&ty) => {
                        self.typed(incoming, ty)
                    }
                    _ => LLVMConstNull(ty),
                };
                LLVMAddIncoming(phi, &mut value, &mut { from }, 1);
            }
            phi
        }
    }
}

#[cfg(test)]
#[path = "owner_words_tests.rs"]
mod tests;
