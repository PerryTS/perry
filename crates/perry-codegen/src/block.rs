//! LLVM IR basic-block builder.
//!
//! Each method appends one textual LLVM IR instruction to an internal buffer;
//! `to_ir` produces the final text.
//!
//! We use `alloca` + `load`/`store` for locals and rely on LLVM's `mem2reg`
//! pass (run automatically by `clang -O2` or higher) to promote them to SSA
//! form — locals just become stack slots at codegen time and LLVM's optimizer
//! sorts out the registers. Explicit `phi` nodes are still emitted for
//! control-flow merges (if/else value context, short-circuit logical ops).

use std::cell::{Cell, Ref, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use crate::codegen::FpContractMode;
use crate::types::LlvmType;

mod eh_scope;
mod fp_flags;
mod reg_counter;
pub(crate) use reg_counter::TaHold;

pub use eh_scope::EhScope;
pub use fp_flags::FpFlags;
pub use reg_counter::RegCounter;

/// Name of the null-guard global in a module without a symbol prefix. A
/// prefixed module uses [`crate::module::LlModule::null_guard_global`].
pub(crate) const DEFAULT_NULL_GUARD_GLOBAL: &str = "perry_null_guard_zero";

pub struct LlBlock {
    pub label: String,
    instructions: Vec<crate::inst::LlInst>,
    terminated: bool,
    counter: Rc<RegCounter>,
    fp_flags: FpFlags,
    /// Provenance of nan-box bitcast results emitted in THIS block, for
    /// round-trip folding (#5334 lever C). A nan-boxed JS value is an `f64`,
    /// so any bit-level work unboxes (`bitcast double -> i64`) and any value
    /// production re-boxes (`bitcast i64 -> double`). When a value is boxed
    /// then immediately unboxed again (or vice versa) the pair is identity:
    /// `bitcast(bitcast(x)) == x`. LLVM folds these via instcombine, but doing
    /// so at emit time reduces optimizer input and compile time too. Maps a
    /// bitcast RESULT reg to its
    /// pre-bitcast source of the OPPOSITE type, scoped to this block so the
    /// source is guaranteed to dominate (SSA, emitted earlier in the same
    /// block).
    i64_from_double: HashMap<String, String>,
    double_from_i64: HashMap<String, String>,
}

/// R-TA-HOLD: a direct call to `callee` needs no refresh of the held
/// typed-array pairs after it: an LLVM intrinsic, a shadow-stack slot store,
/// a write barrier, or a helper that neither writes memory nor can collect.
/// The one filter of the refresh emitter and of the region proof.
pub(crate) fn ta_hold_call_skips(counter: &RegCounter, callee: &str) -> bool {
    callee.starts_with("llvm.")
        || callee.starts_with("js_shadow_")
        || callee.starts_with("js_write_barrier")
        // The module's own `memory(none)` gc-leaf index helper
        // (`expr/index_key.rs`): it reads no heap, writes none, never
        // collects and runs no JavaScript.
        || callee == crate::expr::index_key::NORMALIZE
        // A file-level variable guard returns having done nothing, or throws.
        || callee.starts_with(crate::codegen::thread_guard::PREFIX)
        // The view hold refresh helper itself (a GC leaf that only reads;
        // its caller stores the pair it returns: `expr::ta_hold::emit_refresh`).
        || callee.starts_with(crate::expr::ta_hold::VIEW_REFRESH_PREFIX)
        || (matches!(
            crate::module::helper_memory_effect(callee),
            crate::module::HelperMemoryEffect::None | crate::module::HelperMemoryEffect::ReadOnly
        ) && counter.gc_effects().classify_direct_callee(callee)
            == crate::gc_call_effects::GcCallEffect::CannotCollect)
}

/// A direct call of `name` cannot collect.
pub(crate) fn never_collects(counter: &RegCounter, name: &str) -> bool {
    name.starts_with("llvm.")
        || name.starts_with("js_shadow_")
        || name.starts_with("js_write_barrier")
        || counter.gc_effects().classify_direct_callee(name)
            == crate::gc_call_effects::GcCallEffect::CannotCollect
}

impl LlBlock {
    pub(crate) fn retain_byte_owner_root_slot(&mut self, slot: &str) {
        self.counter.retain_byte_owner_root_slot(slot);
    }

    /// R-TA-HOLD (`expr::ta_hold`): re-derive every held typed-array length
    /// and base on the returning edge of a call that may collect or write
    /// (same callee filter as `dirty_revalidations_before_call`). The direct-
    /// call, void-call and indirect-call emitters of `LlBlock` end here. That
    /// is not what makes a held pair sound: `expr::ta_hold::prove_region`
    /// walks the region's EMITTED IR when it closes and refuses to compile a
    /// region where any call (raw lines included) misses its refresh.
    fn refresh_ta_holds_after_call(&mut self, direct_callee: Option<&str>) {
        if direct_callee.is_some_and(|callee| ta_hold_call_skips(&self.counter, callee)) {
            return;
        }
        if self.counter.ta_hold_depth() == 0 || crate::expr::ta_hold::sabotaged_norefresh() {
            return;
        }
        for hold in self.counter.ta_holds() {
            crate::expr::ta_hold::emit_refresh(self, &hold);
        }
    }

    fn keep_byte_owners_after_call(&mut self, callee: Option<&str>) {
        if callee.is_some_and(|name| never_collects(&self.counter, name)) {
            return;
        }
        let slots = self.counter.byte_owner_root_slots();
        // Negative control: no marker behind any call.
        if slots.is_empty()
            || std::env::var("PERRY_B4_SABOTAGE").ok().as_deref() == Some("owner_call_edge")
        {
            return;
        }
        self.keep_byte_owners(&slots);
    }

    /// Read `slots` into empty instructions LLVM cannot remove.
    pub(crate) fn keep_byte_owners(&mut self, slots: &[String]) {
        // Bound register operands even in a function with many byte locals.
        // These markers are on call edges, never on a bare element access.
        for group in slots.chunks(4) {
            let mut args = Vec::new();
            for slot in group {
                let value = self.load(crate::types::DOUBLE, slot);
                let bits = self.bitcast_double_to_i64(&value);
                args.push(format!("i64 {bits}"));
            }
            let constraints = vec!["r"; args.len()].join(",");
            self.emit_raw(format!(
                "call void asm sideeffect \"\", \"{constraints}\"({}) readnone \"gc-leaf-function\"",
                args.join(", ")
            ));
        }
    }

    pub fn new(label: impl Into<String>, counter: Rc<RegCounter>) -> Self {
        Self::new_with_fp_flags(label, counter, FpFlags::default())
    }

    pub fn new_with_fp_flags(
        label: impl Into<String>,
        counter: Rc<RegCounter>,
        fp_flags: FpFlags,
    ) -> Self {
        Self {
            label: label.into(),
            instructions: Vec::new(),
            terminated: false,
            counter,
            fp_flags,
            i64_from_double: HashMap::new(),
            double_from_i64: HashMap::new(),
        }
    }

    pub(crate) fn counter(&self) -> &RegCounter {
        &self.counter
    }

    pub fn is_terminated(&self) -> bool {
        self.terminated
    }

    /// True if this block's terminator can branch to `label`.
    pub fn branches_to(&self, label: &str) -> bool {
        match self.instructions.last() {
            Some(crate::inst::LlInst::Br { label: l, .. }) => l == label,
            Some(crate::inst::LlInst::CondBr { t, f, .. }) => t == label || f == label,
            _ => false,
        }
    }

    /// Mark the block terminated after emitting a terminator through
    /// `emit_raw` (e.g. `catchswitch`/`catchret` in the SEH dispatch, which
    /// have no dedicated builder methods). Without this the block would
    /// silently accept further instructions after its terminator.
    pub fn mark_terminated(&mut self) {
        self.terminated = true;
    }

    /// #5093: true if this block contains a `call` to anything other than an
    /// `@llvm.*` intrinsic or an inline-asm marker. The class-field versioned
    /// loop uses this to verify AT COMPILE TIME that its fast clone came out
    /// call-free (no runtime call ⇒ no allocation ⇒ no GC ⇒ the
    /// preheader-cached receiver pointer cannot move and the hoisted shape
    /// check cannot be invalidated mid-loop). Intrinsic/libm-style calls
    /// never enter the perry runtime, so they cannot trigger a collection.
    pub fn contains_gc_unsafe_call(&self) -> bool {
        if matches!(
            self.instructions.last(),
            Some(crate::inst::LlInst::Unreachable)
        ) {
            return false;
        }
        self.instructions.iter().any(|i| i.is_gc_unsafe_call())
    }

    /// Allocate a fresh SSA register name in the enclosing function's
    /// virtual register pool (e.g. `"%r42"`). Safe to call between
    /// `gep` / other instructions that may emit sub-registers. Pair with
    /// `emit_raw` when you need a custom instruction whose type string
    /// isn't in the `LlvmType` alphabet (e.g. a literal `[N x i32]`
    /// array type passed to `getelementptr`).
    pub fn fresh_reg(&mut self) -> String {
        self.reg()
    }

    /// Typed twin of [`emit`]: same terminator discipline, no line
    /// formatting.
    fn push_inst(&mut self, mut inst: crate::inst::LlInst) {
        if self.terminated {
            return;
        }
        crate::layout_ordinals::word_cells::resolve(self, &mut inst);
        // A call emitted into a slow arm says so at its site: the statement
        // has to survive the statepoint rewrite, which keeps the site's
        // attributes and drops the callee's (`inprocess/cold_paths.rs`).
        match &mut inst {
            // An intrinsic is no call, and neither is a root-lowering
            // directive (`js_shadow_*`): the native-roots lowering reads it
            // as written and erases it (`function/precise_roots.rs`).
            crate::inst::LlInst::Call {
                callee,
                cold,
                frame,
                ..
            } if !crate::gc_call_effects::site_never_cold(callee) => {
                *cold = self.cold_call_sites();
                *frame = self.counter.copied_frame();
            }
            crate::inst::LlInst::CallIndirect { cold, frame, .. } => {
                *cold = self.cold_call_sites();
                *frame = self.counter.copied_frame();
            }
            crate::inst::LlInst::Store { ptr, .. } => {
                if let Some((callee, args)) = self
                    .counter
                    .thread_guard(ptr)
                    .and_then(|guard| guard.before_store())
                {
                    self.emit_thread_guard(callee, args);
                }
            }
            crate::inst::LlInst::Load { dst, ty, ptr, .. } => {
                if let Some(guard) = self.counter.thread_guard(ptr) {
                    let (dst, ty) = (dst.clone(), *ty);
                    self.instructions.push(inst);
                    let value = if ty == crate::types::I64 {
                        self.bitcast_i64_to_double(&dst)
                    } else {
                        debug_assert_eq!(ty, crate::types::DOUBLE, "a file-level slot is a word");
                        dst
                    };
                    if let Some((callee, args)) = guard.after_load(&value) {
                        self.emit_thread_guard(callee, args);
                    }
                    return;
                }
            }
            _ => {}
        }
        self.instructions.push(inst);
    }

    /// Call a file-level variable guard (`codegen::thread_guard`). It returns
    /// having done nothing or throws, and never collects: no revalidation, no
    /// root refresh, only the unwind edge of an open handler scope.
    fn emit_thread_guard(&mut self, callee: &str, args: Vec<(LlvmType, String)>) {
        if let Some(lpad) = self.counter.current_eh_unwind_label() {
            let cont = format!("eh.cont{}", self.counter.next());
            let args: Vec<String> = args.iter().map(|(t, v)| format!("{t} {v}")).collect();
            self.emit(format!(
                "invoke void @{callee}({}) \"gc-leaf-function\" to label %{cont} unwind label %{lpad}",
                args.join(", ")
            ));
            self.emit_inline_label(&cont);
        } else {
            self.instructions.push(crate::inst::LlInst::Call {
                dst: None,
                ret: "void",
                callee: callee.to_string(),
                args,
                cconv: None,
                gc_leaf: true,
                no_inline: false,
                cold: false,
                frame: self.counter.copied_frame(),
            });
        }
    }

    fn emit(&mut self, line: impl Into<String>) {
        // Never emit instructions after a terminator — LLVM rejects them and
        // the symptom is a confusing `clang` parse error many lines later.
        // We silently drop them: this mirrors a common bug pattern in anvil
        // where catch-all statement visitors occasionally fall through past
        // an already-emitted `ret`/`br`.
        if self.terminated {
            return;
        }
        let mut inst = crate::inst::LlInst::Raw(format!("  {}", line.into()));
        crate::layout_ordinals::word_cells::resolve(self, &mut inst);
        self.instructions.push(inst);
    }

    fn reg(&self) -> String {
        format!("%r{}", self.counter.next())
    }

    /// Invalidate every nested packed receiver whose live raw address may be
    /// observed after this call. Intrinsics cannot enter Perry or user code.
    /// Shadow-stack operations and write barriers are also safe: both families
    /// are noncollecting GC bookkeeping and cannot mutate the guarded object's
    /// JS-visible shape, prototype, length, or indexed values. Audited pure
    /// and readonly declarations share that same proof. Every other
    /// direct call stays conservative, including unknown GC-leaf helpers that
    /// may perform a semantic write without collecting.
    fn dirty_revalidations_before_call(&mut self, direct_callee: Option<&str>) {
        if direct_callee.is_some_and(|callee| {
            callee.starts_with("llvm.")
                || callee.starts_with("js_shadow_")
                || callee.starts_with("js_write_barrier")
                // The declaration's existing memory-effect contract is also
                // the receiver proof's contract: no writes or collection can
                // change its backing, bounds or JS-visible state.
                || (matches!(crate::module::helper_memory_effect(callee),
                    crate::module::HelperMemoryEffect::None | crate::module::HelperMemoryEffect::ReadOnly)
                    && self.counter.gc_effects().classify_direct_callee(callee)
                        == crate::gc_call_effects::GcCallEffect::CannotCollect)
        }) {
            return;
        }
        self.counter.bump_call_epoch();
        for slot in self.counter.stable_packed_revalidation_slots() {
            self.store(crate::types::I1, "1", &slot);
        }
        for slot in self.counter.byte_access_dirty_slots() {
            self.store(crate::types::I8, "0", &slot);
        }
        for slot in self.counter.guard_memo_slots() {
            self.store(crate::types::I8, "0", &slot);
        }
        #[cfg(test)]
        let skip =
            std::env::var("PERRY_PIP_SABOTAGE").ok().as_deref() == Some("map_entry_call_edge");
        #[cfg(not(test))]
        let skip = false;
        if !skip {
            for slot in self.counter.map_entry_slots() {
                self.store(crate::types::I64, "0", &slot);
            }
        }
    }

    /// The function's call epoch (`RegCounter::call_epoch`).
    pub(crate) fn call_epoch(&self) -> u64 {
        self.counter.call_epoch()
    }

    pub fn next_reg(&self) -> String {
        self.reg()
    }

    pub fn emit_raw(&mut self, line: impl Into<String>) {
        self.emit(line);
    }

    /// Invoke-EH (#7302): emit the continuation label that follows an
    /// `invoke` inline in this block's instruction stream. Flush-left (no
    /// two-space instruction indent) so IR-consuming tools that anchor
    /// labels at column 0 (`scripts/gc/gc_root_dominance_check.py`'s LABEL_RE)
    /// keep parsing the block structure correctly.
    fn emit_inline_label(&mut self, label: &str) {
        if self.terminated {
            return;
        }
        self.instructions
            .push(crate::inst::LlInst::Raw(format!("{}:", label)));
    }

    /// Number of instructions currently in this block. Used by
    /// `LlFunction::mark_entry_init_boundary` to record where the entry
    /// block's "prelude" (init calls) ends so post-init hoisted setup
    /// (e.g. cached global loads) can be spliced in at exactly that
    /// point — after the inits run but before user code, so the load
    /// dominates every use yet sees the up-to-date global value.
    pub fn instruction_count(&self) -> usize {
        self.instructions.len()
    }

    /// Release emission-only storage once the enclosing function is complete.
    /// Keep instructions intact for root reload, rendering and native emission.
    pub(crate) fn reclaim_emission_storage(&mut self) {
        self.i64_from_double = HashMap::new();
        self.double_from_i64 = HashMap::new();
        // Moved to a new block of the exact size, not `shrink_to_fit`: the
        // compiler's allocator (mimalloc) leaves a block in place that is
        // still half used, and a grown vector is.
        if self.instructions.len() < self.instructions.capacity() {
            let mut exact = Vec::with_capacity(self.instructions.len());
            exact.append(&mut self.instructions);
            self.instructions = exact;
        }
    }

    /// The block's instructions. Used by `LlFunction::to_ir` (entry-block
    /// boundary splice) and `estimated_ir_bytes`; renders happen through
    /// [`crate::inst::LlInst::render_into`] so typed variants need no
    /// intermediate `String` per line.
    pub fn insts(&self) -> &[crate::inst::LlInst] {
        &self.instructions
    }

    /// Mutable instruction list, for the whole-function passes that run after
    /// lowering. See [`crate::root_reload`]. Not for emitters — they go through
    /// [`LlBlock::push_inst`] / [`LlBlock::emit`], which keep the terminator
    /// discipline and the try-region bookkeeping.
    pub(crate) fn insts_mut(&mut self) -> &mut Vec<crate::inst::LlInst> {
        &mut self.instructions
    }

    /// Let `emit` add instructions in front of instruction `at`, also in a
    /// finished block (whose emitters otherwise drop what comes after the
    /// terminator). `at` is not behind the terminator.
    pub(crate) fn emit_before(&mut self, at: usize, emit: impl FnOnce(&mut Self)) {
        let rest = self.instructions.split_off(at);
        debug_assert!(!self.terminated || !rest.is_empty());
        let terminated = std::mem::replace(&mut self.terminated, false);
        emit(self);
        self.instructions.extend(rest);
        self.terminated = terminated;
    }

    /// Reopen a block an emitter closed with a plain `br` whose contents it
    /// fills later (the lazy receiver-run re-proof,
    /// `expr::layout_read::Pending`): removes that terminator and returns
    /// its target. `None` (and no change) for any other last instruction.
    pub(crate) fn reopen_br(&mut self) -> Option<String> {
        match self.instructions.last() {
            Some(crate::inst::LlInst::Br { label, meta: None }) => {
                let label = label.clone();
                self.instructions.pop();
                self.terminated = false;
                Some(label)
            }
            _ => None,
        }
    }

    /// The second operand of the `Bin`/`ICmp` instruction defining `dst`.
    pub(crate) fn operand_b(&self, dst: &str) -> Option<&str> {
        self.instructions.iter().find_map(|inst| match inst {
            crate::inst::LlInst::Bin { dst: d, b, .. }
            | crate::inst::LlInst::ICmp { dst: d, b, .. }
                if d == dst =>
            {
                Some(b.as_str())
            }
            _ => None,
        })
    }

    /// Replace the second operand of the `Bin`/`ICmp` instruction defining
    /// `dst` (a receiver run's proof mask, `expr::layout_read::MaskTest`).
    /// Returns whether that instruction exists.
    pub(crate) fn set_operand_b(&mut self, dst: &str, value: &str) -> bool {
        for inst in &mut self.instructions {
            match inst {
                crate::inst::LlInst::Bin { dst: d, b, .. }
                | crate::inst::LlInst::ICmp { dst: d, b, .. }
                    if d == dst =>
                {
                    *b = value.to_string();
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    /// Replace the value the phi `dst` takes from predecessor `pred`.
    /// Returns whether that phi and incoming edge exist.
    pub(crate) fn set_phi_incoming(&mut self, dst: &str, pred: &str, value: &str) -> bool {
        for inst in &mut self.instructions {
            if let crate::inst::LlInst::Phi { dst: d, pairs, .. } = inst
                && d == dst
            {
                if let Some(pair) = pairs.iter_mut().find(|(_, l)| l == pred) {
                    pair.0 = value.to_string();
                    return true;
                }
                return false;
            }
        }
        false
    }

    // -------- Arithmetic (double) --------
    //
    // FP ops are emitted with no LLVM fast-math flags by default. Setting
    // `FpFlags::fast_math = true` (driven by the `--fast-math` CLI flag,
    // `PERRY_FAST_MATH=1` env var, or `perry.fastMath` in package.json)
    // adds `reassoc`; setting `fp_contract_mode` to `on` or `fast`
    // adds `contract` to every fadd/fsub/fmul/fdiv/frem/fneg.
    //
    // What the two independent flags actually buy:
    //   - `reassoc`: lets LLVM reorder `(a + b) + c → a + (b + c)`, which
    //     is what the loop-vectorizer needs to break a serial accumulator
    //     chain into 4 parallel accumulators. The win is real (and large)
    //     on tight `sum += constant` loops — measured ~7x on M-series
    //     ARM64. On data-dependent reductions (`sum += xs[i]`), the
    //     measured win is ~0% (LLVM can't fully vectorize, and Node
    //     vectorizes too where it can).
    //   - `contract`: allow fused multiply-add (FMA). On dot-product
    //     style code (`a*b + c`), allows fusing into a single FMA
    //     instruction with a single rounding step. Measured ~0% effect
    //     on M-series ARM64 in our benchmarks (FMA latency matches
    //     fmul+fadd here; Node also emits FMA where it can).
    //
    // What the two flags break: ECMAScript bit-exact f64 semantics. With
    // both on, ~30% of randomly-generated FP programs diverge from Node
    // by 1 ULP. Examples: `(a/b) * b` gets rewritten to `(a*b) / b`, and
    // `a*b + c` becomes a fused FMA. Without them, ~6% still diverge
    // (residual from the LLVM SLP vectorizer at -O3, not gated by these
    // per-instruction flags). Default is OFF so the bit-exact case is
    // the user's default experience.
    //
    // We deliberately DON'T emit the full `fast` flag set (`nnan ninf nsz
    // arcp contract afn reassoc`) even when fast-math is on. `nnan` and
    // `ninf` in particular are UB-style flags — they tell LLVM to assume
    // no NaN or Inf inputs, which is catastrophic for Perry: NaN-boxing
    // uses NaN bit patterns for EVERY non-number value (strings, objects,
    // null, undefined, booleans). Passing `-ffast-math` to clang was
    // tried briefly at v0.2-era commit 083ce16 and reverted two days
    // later in b5a8c83f because `-ffinite-math-only` (implied by
    // `-ffast-math`) made LLVM replace TAG_NULL / TAG_UNDEFINED
    // constants with 0.0 at codegen time. The clang step passes
    // `-fno-math-errno` only — every fast-math effect in Perry comes
    // from the per-instruction FMFs emitted here.

    pub fn fadd(&mut self, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "fadd",
            pre: self.fp_flags.fmf_prefix(),
            ty: "double",
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    /// `fadd reassoc` for ONE instruction, independent of the module's
    /// `--fast-math` setting (#9363).
    ///
    /// Only the caller's proof licenses this: the addends are byte reads
    /// (magnitude <= 255, or the `undefined`-box NaN out of range) and the
    /// enclosing loop's trip count is bounded, so every partial sum is either
    /// an exactly-representable integer far below 2^53 — where f64 addition
    /// is associative, so ANY grouping is bit-identical — or a NaN, which
    /// propagates through every grouping alike. That is an exactness argument
    /// about the value range, not a tolerance argument, which is why it does
    /// not need `--fast-math` (whose global reassociation is NOT sound for
    /// arbitrary f64 chains and is correctly off by default).
    ///
    /// `contract` is deliberately NOT added: FMA fusion changes rounding of
    /// multiply/add pairs, which this proof says nothing about.
    pub fn fadd_reassoc(&mut self, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "fadd",
            pre: "reassoc ",
            ty: "double",
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn fsub(&mut self, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "fsub",
            pre: self.fp_flags.fmf_prefix(),
            ty: "double",
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn fmul(&mut self, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "fmul",
            pre: self.fp_flags.fmf_prefix(),
            ty: "double",
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn fdiv(&mut self, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "fdiv",
            pre: self.fp_flags.fmf_prefix(),
            ty: "double",
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn frem(&mut self, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "frem",
            pre: self.fp_flags.fmf_prefix(),
            ty: "double",
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    /// `freeze <ty> a` (see [`crate::inst::LlInst::Freeze`]).
    pub fn freeze(&mut self, ty: LlvmType, a: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Freeze {
            dst: r.clone(),
            ty,
            a: a.to_string(),
        });
        r
    }

    pub fn fneg(&mut self, a: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::FNeg {
            dst: r.clone(),
            pre: self.fp_flags.fmf_prefix(),
            a: a.to_string(),
        });
        r
    }

    // -------- Comparisons --------

    /// Float comparison. `cond` is an LLVM predicate string: `olt`, `ole`,
    /// `ogt`, `oge`, `oeq`, `one`, `ord`, `uno`, …
    pub fn fcmp(&mut self, cond: &str, a: &str, b: &str) -> String {
        self.fcmp_ty(crate::types::DOUBLE, cond, a, b)
    }

    /// `fcmp` on an operand type other than `double` — a `float` in the
    /// native lattice, above all. The untyped [`Self::fcmp`] above assumes
    /// `double`; calling it on a `float` emits IR LLVM rejects.
    pub fn fcmp_ty(&mut self, ty: LlvmType, cond: &str, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::FCmp {
            dst: r.clone(),
            pred: cond.to_string(),
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn icmp_eq(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::ICmp {
            dst: r.clone(),
            pred: "eq",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn icmp_ne(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::ICmp {
            dst: r.clone(),
            pred: "ne",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn icmp_slt(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::ICmp {
            dst: r.clone(),
            pred: "slt",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn icmp_sgt(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::ICmp {
            dst: r.clone(),
            pred: "sgt",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn icmp_sle(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::ICmp {
            dst: r.clone(),
            pred: "sle",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn icmp_ult(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::ICmp {
            dst: r.clone(),
            pred: "ult",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn icmp_ule(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::ICmp {
            dst: r.clone(),
            pred: "ule",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn icmp_ugt(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::ICmp {
            dst: r.clone(),
            pred: "ugt",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn icmp_uge(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::ICmp {
            dst: r.clone(),
            pred: "uge",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn icmp_sge(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::ICmp {
            dst: r.clone(),
            pred: "sge",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    // -------- Memory --------

    /// An `alloca` in THIS block. Legal only while this is the entry block
    /// (the parameter prologues): anywhere else the slot is a per-execution
    /// stack bump, and `LlFunction::for_each_final_item` refuses it (#10463).
    /// Lowering code allocates with `LlFunction::alloca_entry` /
    /// `alloca_entry_array`, which place the slot in the entry block whatever
    /// block is current.
    pub fn alloca(&mut self, ty: LlvmType) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Alloca { dst: r.clone(), ty });
        r
    }

    pub fn load(&mut self, ty: LlvmType, ptr: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Load {
            dst: r.clone(),
            ty,
            ptr: ptr.to_string(),
            flavor: crate::inst::LoadFlavor::Plain,
        });
        r
    }

    /// Load the word of a file-level slot only to compare it with a value the
    /// code already holds. Nothing is read through it, so it takes no thread
    /// guard (`codegen::thread_guard`): on a worker it equals no local object.
    pub(crate) fn load_slot_identity(&mut self, ty: LlvmType, ptr: &str) -> String {
        let r = self.reg();
        if !self.terminated {
            self.instructions.push(crate::inst::LlInst::Load {
                dst: r.clone(),
                ty,
                ptr: ptr.to_string(),
                flavor: crate::inst::LoadFlavor::Plain,
            });
        }
        r
    }

    pub fn load_aligned(&mut self, ty: LlvmType, ptr: &str, alignment: u32) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Load {
            dst: r.clone(),
            ty,
            ptr: ptr.to_string(),
            flavor: crate::inst::LoadFlavor::Aligned(alignment),
        });
        r
    }

    /// Load with `volatile` — prevents the optimizer from caching,
    /// reordering, or eliminating loads of runtime-mutated guard globals.
    pub fn load_volatile(&mut self, ty: LlvmType, ptr: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Load {
            dst: r.clone(),
            ty,
            ptr: ptr.to_string(),
            flavor: crate::inst::LoadFlavor::Volatile,
        });
        r
    }

    /// Monotonic atomic load for an authoritative global whose value is a
    /// fast-path gate, but which does not publish any accompanying memory.
    pub fn load_atomic_monotonic(&mut self, ty: LlvmType, ptr: &str, alignment: u32) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Load {
            dst: r.clone(),
            ty,
            ptr: ptr.to_string(),
            flavor: crate::inst::LoadFlavor::AtomicMonotonic(alignment),
        });
        r
    }

    /// Unordered atomic load of a monotone runtime latch (#11915): atomic (no
    /// data race with the runtime's writer) but unordered, so the backend can
    /// fold it into a compare with memory.
    pub fn load_atomic_unordered(&mut self, ty: LlvmType, ptr: &str, alignment: u32) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Load {
            dst: r.clone(),
            ty,
            ptr: ptr.to_string(),
            flavor: crate::inst::LoadFlavor::AtomicUnordered(alignment),
        });
        r
    }

    /// Acquire atomic load for a sticky runtime gate whose publishing store is
    /// release-ordered. The explicit alignment is required by LLVM atomics.
    pub fn load_atomic_acquire(&mut self, ty: LlvmType, ptr: &str, alignment: u32) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Load {
            dst: r.clone(),
            ty,
            ptr: ptr.to_string(),
            flavor: crate::inst::LoadFlavor::AtomicAcquire(alignment),
        });
        r
    }

    /// Sequentially-consistent atomic load for globals shared with runtime
    /// atomics. The explicit alignment is required by LLVM atomic loads.
    pub fn load_atomic_seq_cst(&mut self, ty: LlvmType, ptr: &str, alignment: u32) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Load {
            dst: r.clone(),
            ty,
            ptr: ptr.to_string(),
            flavor: crate::inst::LoadFlavor::AtomicSeqCst(alignment),
        });
        r
    }

    /// (Issue #52) Load tagged with `!invariant.load !0`. LLVM's GVN +
    /// LICM are allowed to hoist these loads out of any enclosing loop —
    /// the contract is that the loaded memory does not change between
    /// observable executions of the instruction. Use ONLY for values
    /// that are genuinely loop-invariant (e.g. a Buffer's `length`
    /// field, which stays pinned for the lifetime of the buffer since
    /// `Buffer.alloc(N)` never grows/shrinks).
    ///
    /// Misuse corrupts output silently: LLVM will cache the first
    /// value and reuse it across iterations even if the underlying
    /// memory changes.
    pub fn load_invariant(&mut self, ty: LlvmType, ptr: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Load {
            dst: r.clone(),
            ty,
            ptr: ptr.to_string(),
            flavor: crate::inst::LoadFlavor::Invariant,
        });
        r
    }

    pub fn store(&mut self, ty: LlvmType, val: &str, ptr: &str) {
        self.push_inst(crate::inst::LlInst::Store {
            ty,
            val: val.to_string(),
            ptr: ptr.to_string(),
            volatile: false,
            align: None,
        });
    }

    pub fn store_aligned(&mut self, ty: LlvmType, val: &str, ptr: &str, alignment: u32) {
        self.push_inst(crate::inst::LlInst::Store {
            ty,
            val: val.to_string(),
            ptr: ptr.to_string(),
            volatile: false,
            align: Some(alignment),
        });
    }

    /// Store with `volatile` — prevents optimizer from eliminating or
    /// reordering. Used for module globals.
    pub fn store_volatile(&mut self, ty: LlvmType, val: &str, ptr: &str) {
        self.push_inst(crate::inst::LlInst::Store {
            ty,
            val: val.to_string(),
            ptr: ptr.to_string(),
            volatile: true,
            align: None,
        });
    }

    // -------- Conversions / bitcasts --------

    pub fn bitcast_i64_to_double(&mut self, val: &str) -> String {
        // #5334 lever C: fold `bitcast i64 (bitcast double %x to i64) to double`
        // back to %x — the round-trip is identity. The source dominates (same
        // block, emitted earlier), so reusing it is always valid SSA.
        if let Some(src) = self.i64_from_double.get(val) {
            return src.clone();
        }
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Cast {
            dst: r.clone(),
            op: "bitcast",
            from: "i64",
            v: val.to_string(),
            to: "double",
        });
        if !self.terminated {
            self.double_from_i64.insert(r.clone(), val.to_string());
        }
        r
    }

    pub fn bitcast_double_to_i64(&mut self, val: &str) -> String {
        // #5334 lever C: fold `bitcast double (bitcast i64 %x to double) to i64`
        // back to %x — the round-trip is identity.
        if let Some(src) = self.double_from_i64.get(val) {
            return src.clone();
        }
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Cast {
            dst: r.clone(),
            op: "bitcast",
            from: "double",
            v: val.to_string(),
            to: "i64",
        });
        if !self.terminated {
            self.i64_from_double.insert(r.clone(), val.to_string());
        }
        r
    }

    /// Reinterpret a 32-bit integer lane as an IEEE-754 single.
    ///
    /// The dynamic `obj[i]` typed-array arm loads a 4-byte lane ONCE and
    /// resolves `Int32Array` / `Uint32Array` / `Float32Array` from it with
    /// `select`s instead of three loads behind three branches, so the
    /// `Float32Array` form needs this reinterpretation of the same register.
    pub fn bitcast_i32_to_float(&mut self, val: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Cast {
            dst: r.clone(),
            op: "bitcast",
            from: "i32",
            v: val.to_string(),
            to: "float",
        });
        r
    }

    pub fn sitofp(&mut self, from_ty: LlvmType, val: &str, to_ty: LlvmType) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Cast {
            dst: r.clone(),
            op: "sitofp",
            from: from_ty,
            v: val.to_string(),
            to: to_ty,
        });
        r
    }

    pub fn uitofp(&mut self, from_ty: LlvmType, val: &str, to_ty: LlvmType) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Cast {
            dst: r.clone(),
            op: "uitofp",
            from: from_ty,
            v: val.to_string(),
            to: to_ty,
        });
        r
    }

    pub fn fpext(&mut self, from_ty: LlvmType, val: &str, to_ty: LlvmType) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Cast {
            dst: r.clone(),
            op: "fpext",
            from: from_ty,
            v: val.to_string(),
            to: to_ty,
        });
        r
    }

    pub fn fptrunc(&mut self, from_ty: LlvmType, val: &str, to_ty: LlvmType) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Cast {
            dst: r.clone(),
            op: "fptrunc",
            from: from_ty,
            v: val.to_string(),
            to: to_ty,
        });
        r
    }

    pub fn fptosi(&mut self, from_ty: LlvmType, val: &str, to_ty: LlvmType) -> String {
        // INTSUM1: a double an exact integer chain made is its i64 exactly.
        if from_ty == crate::types::DOUBLE
            && to_ty == crate::types::I64
            && let Some(int) = self.counter.exact_double_source(val)
        {
            return int;
        }
        // Where the conversion to i32 is defined (the double is an int32)
        // it is the low half of that i64. LLVM does not fold
        // `fptosi (sitofp i64)`.
        if from_ty == crate::types::DOUBLE
            && to_ty == crate::types::I32
            && let Some(int) = self.counter.exact_double_source(val)
        {
            return self.trunc(crate::types::I64, &int, crate::types::I32);
        }
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Cast {
            dst: r.clone(),
            op: "fptosi",
            from: from_ty,
            v: val.to_string(),
            to: to_ty,
        });
        r
    }

    pub fn fptoui(&mut self, from_ty: LlvmType, val: &str, to_ty: LlvmType) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Cast {
            dst: r.clone(),
            op: "fptoui",
            from: from_ty,
            v: val.to_string(),
            to: to_ty,
        });
        r
    }

    /// Lean ToInt32 for compiler-internal coercions (array/element INDEXES,
    /// POD field narrowing): `fptosi` with a NaN/Infinity guard. NaN and
    /// ±Infinity produce 0 (per spec); normal values go through
    /// `fptosi(f64→i64) + trunc(i64→i32)`. Exact for every `|v| < 2^63`;
    /// finite values beyond that are poison — acceptable ONLY because index
    /// paths reject huge keys before element access (they route to the
    /// by-name/dynamic fallbacks) and these sites sit in structurally-gated
    /// hot loops that must stay lean. User-visible ToInt32 (`x | 0`,
    /// bitwise operands) must use `FnCtx::toint32_wrap` instead.
    pub fn toint32(&mut self, val: &str) -> String {
        use crate::types::{DOUBLE, I1, I32, I64};
        let is_nan = self.fcmp("uno", val, "0.0");
        let fabs = self.call(DOUBLE, "llvm.fabs.f64", &[(DOUBLE, val)]);
        let is_inf = self.fcmp("oeq", &fabs, "0x7FF0000000000000");
        let is_bad = self.or(I1, &is_nan, &is_inf);
        let safe = self.select(I1, &is_bad, DOUBLE, "0.0", val);
        let as_i64 = self.fptosi(DOUBLE, &safe, I64);
        self.trunc(I64, &as_i64, I32)
    }

    /// ECMAScript ToInt32, exact for ALL inputs. NaN and ±Infinity produce 0
    /// (per spec); every finite value truncates toward zero and reduces
    /// modulo 2^32 before the two's-complement reinterpretation. The modular
    /// step matters: a bare `fptosi` is LLVM poison for finite `|v| >= 2^63`,
    /// so `(1e20) | 0` printed NaN instead of 1661992960 (CodeRabbit review
    /// on #5466; the hole predates the branch).
    ///
    /// Implemented as branchless integer exponent/mantissa manipulation on
    /// the f64 bits (the classic softfloat ToInt32): `value = ±mant ×
    /// 2^(bexp−1075)`, so shifting the 53-bit mantissa by the unbiased
    /// exponent yields the integer part mod 2^64, and the final `trunc`
    /// takes it mod 2^32. No `frem`/`fptosi` and no calls — an earlier
    /// `frem`-based reduction tripped the native-abi-proof structural gate
    /// on Linux (`unsupported_instruction` vectorization diagnostics) even
    /// though it was semantically right. Over-wide shifts are clamped
    /// (poison otherwise); every clamped case is mathematically 0 anyway.
    ///
    /// Branchless and single-block, so it costs the whole tower on every
    /// evaluation. Expression lowering wants `FnCtx::toint32_wrap`, which
    /// takes a guarded `fptosi` for `|v| < 2^63` and keeps this as its cold
    /// exact arm (#10897).
    pub fn toint32_wrap_branchless(&mut self, val: &str) -> String {
        use crate::types::{I1, I32, I64};
        // ARMv8.3 FEAT_JSCVT: `fjcvtzs` IS ECMAScript ToInt32 in one
        // instruction — truncate toward zero, wrap modulo 2^32, NaN/±Inf/-0
        // → 0. Replaces the ~25-op branchless tower below on targets that
        // have it (all Apple Silicon); the tower remains the portable path.
        if crate::codegen::helpers::jscvt_enabled() {
            let r = self.reg();
            self.push_inst(crate::inst::LlInst::Call {
                dst: Some(r.clone()),
                ret: "i32",
                callee: "llvm.aarch64.fjcvtzs".to_string(),
                args: vec![("double", val.to_string())],
                cconv: None,
                gc_leaf: false,
                no_inline: false,
                cold: false,
                frame: None,
            });
            return r;
        }
        let bits = self.bitcast_double_to_i64(val);
        let exp_shifted = self.lshr(I64, &bits, "52");
        let bexp = self.and(I64, &exp_shifted, "2047");
        // NaN / ±Infinity (biased exponent 0x7FF) → 0.
        let is_bad = self.icmp_eq(I64, &bexp, "2047");
        // |v| < 1 (biased exponent < 1023: ±0, denormals, fractions) → 0.
        let too_small = self.icmp_ult(I64, &bexp, "1023");
        // 53-bit significand: fraction bits | implicit leading bit (2^52).
        let frac = self.and(I64, &bits, "4503599627370495");
        let mant = self.or(I64, &frac, "4503599627370496");
        let epos = self.sub(I64, &bexp, "1075");
        let eneg = self.sub(I64, "1075", &bexp);
        let shift_right = self.icmp_sgt(I64, &eneg, "0");
        let rsh_over = self.icmp_sgt(I64, &eneg, "63");
        let rsh_clamped = self.select(I1, &rsh_over, I64, "63", &eneg);
        let rsh_amt = self.select(I1, &shift_right, I64, &rsh_clamped, "0");
        // mant × 2^epos with epos ≥ 64 is ≡ 0 (mod 2^64); zeroed below.
        let lsh_huge = self.icmp_sgt(I64, &epos, "63");
        let lsh_clamped = self.select(I1, &lsh_huge, I64, "0", &epos);
        let lsh_amt = self.select(I1, &shift_right, I64, "0", &lsh_clamped);
        let rshifted = self.lshr(I64, &mant, &rsh_amt);
        let magnitude = self.shl(I64, &rshifted, &lsh_amt);
        let negative = self.icmp_slt(I64, &bits, "0");
        let negated = self.sub(I64, "0", &magnitude);
        let signed = self.select(I1, &negative, I64, &negated, &magnitude);
        let zero_bad = self.or(I1, &is_bad, &too_small);
        let zero_all = self.or(I1, &zero_bad, &lsh_huge);
        let wrapped = self.select(I1, &zero_all, I64, "0", &signed);
        self.trunc(I64, &wrapped, I32)
    }

    /// The `i32` that `val` was widened from, when this block defines `val`
    /// as `sitofp`/`uitofp i32 -> double`. ToInt32 of such a double is that
    /// i32 exactly (the same bits, for `uitofp`), so a conversion of a value
    /// that just left the int32 domain — a `| 0` result entering an i32 slot
    /// — needs no instructions at all.
    /// INTSUM1: record that `double` is exactly the i64 `int`
    /// ([`RegCounter::note_exact_double`]).
    pub(crate) fn note_exact_double(&self, double: &str, int: &str) {
        self.counter.note_exact_double(double, int);
    }

    /// The `i32` `index` is an array index read unsigned
    /// ([`RegCounter::note_unsigned_index`]).
    pub(crate) fn note_unsigned_index(&self, index: &str) {
        self.counter.note_unsigned_index(index);
    }

    /// The Number of the element key `index` (an `i32`): `uitofp` of an
    /// unsigned index ([`Self::note_unsigned_index`]), else `sitofp`.
    pub(crate) fn index_key_double(&mut self, index: &str) -> String {
        use crate::types::{DOUBLE, I32};
        if self.counter.is_unsigned_index(index) {
            self.uitofp(I32, index, DOUBLE)
        } else {
            self.sitofp(I32, index, DOUBLE)
        }
    }

    /// The i64 an exact-chain double was made beside, anywhere in this
    /// function ([`RegCounter::exact_double_source`]).
    pub(crate) fn exact_double_source(&self, double: &str) -> Option<String> {
        self.counter.exact_double_source(double)
    }

    pub fn widened_i32_source(&self, val: &str) -> Option<String> {
        self.i32_widening(val).map(|(_, int)| int)
    }

    /// The i32 this block widened `val` from with `sitofp`: `val` is that
    /// signed int32 exactly (a `uitofp` source, unsigned, is `None`).
    pub(crate) fn signed_i32_source(&self, val: &str) -> Option<String> {
        self.i32_widening(val)
            .and_then(|(op, int)| (op == "sitofp").then_some(int))
    }

    /// The cast (`sitofp` / `uitofp`) and the i32 this block made `val` from.
    fn i32_widening(&self, val: &str) -> Option<(&'static str, String)> {
        use crate::types::{DOUBLE, I32};
        // Only `sitofp`/`uitofp` make such a double, and both name it with
        // `reg()`: `%r<digits>`. A constant or a parameter cannot be one, so
        // it needs no scan.
        let is_reg = val
            .strip_prefix("%r")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if !is_reg {
            return None;
        }
        // SSA: the first instruction (from the end) that defines `val` is its
        // only definition, so the scan ends there.
        let def = self
            .instructions
            .iter()
            .rev()
            .find(|inst| inst.defines(val))?;
        match def {
            crate::inst::LlInst::Cast {
                op: op @ ("sitofp" | "uitofp"),
                from,
                v,
                to,
                ..
            } if *from == I32 && *to == DOUBLE => Some((*op, v.clone())),
            _ => None,
        }
    }

    /// Fast ToInt32 — skip NaN/Infinity guards. Use ONLY when the input
    /// is known to be a finite number (e.g., result of integer arithmetic,
    /// `sitofp(i32)`, or a value that went through `toint32` already).
    /// A double this block widened from an i32 gives that i32 back.
    pub fn toint32_fast(&mut self, val: &str) -> String {
        use crate::types::{I32, I64};
        if let Some(int) = self.widened_i32_source(val) {
            return int;
        }
        let as_i64 = self.fptosi(crate::types::DOUBLE, val, I64);
        self.trunc(I64, &as_i64, I32)
    }

    pub fn trunc(&mut self, from_ty: LlvmType, val: &str, to_ty: LlvmType) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Cast {
            dst: r.clone(),
            op: "trunc",
            from: from_ty,
            v: val.to_string(),
            to: to_ty,
        });
        r
    }

    pub fn zext(&mut self, from_ty: LlvmType, val: &str, to_ty: LlvmType) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Cast {
            dst: r.clone(),
            op: "zext",
            from: from_ty,
            v: val.to_string(),
            to: to_ty,
        });
        r
    }

    pub fn sext(&mut self, from_ty: LlvmType, val: &str, to_ty: LlvmType) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Cast {
            dst: r.clone(),
            op: "sext",
            from: from_ty,
            v: val.to_string(),
            to: to_ty,
        });
        r
    }

    pub fn inttoptr(&mut self, from_ty: LlvmType, val: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Cast {
            dst: r.clone(),
            op: "inttoptr",
            from: from_ty,
            v: val.to_string(),
            to: "ptr",
        });
        r
    }

    /// Load i32 from a NaN-unboxed pointer, with a null guard.
    /// If the pointer is < 4096 (null, TAG_UNDEFINED lower bits, or
    /// a small handle), returns 0 instead of dereferencing.
    /// Used for .length reads and bounds checks on arrays/strings.
    ///
    /// Uses the module's null-guard global (`@perry_null_guard_zero`, or
    /// its module-prefixed spelling under `LlModule::set_symbol_prefix`) — a
    /// module-global i32 initialized to 0 that serves as a safe dereference
    /// target.
    ///
    /// (Issue #52) The length load is tagged `!invariant.load` — once
    /// resolved, an Array/Buffer's length field at offset 0 of the
    /// header is only mutated by in-place array-growth paths
    /// (IndexSet with realloc, `push`/`splice`). The tag lets LLVM's
    /// LICM hoist the load out of any read-only loop even when the
    /// intervening code contains calls the optimizer can't prove
    /// length-preserving. Writers (`IndexSet` slow path, `push`, etc.)
    /// use the plain `store`/`load` sequence on the same field, so
    /// they don't invalidate the invariant-tagged load *for this
    /// particular SSA value* — LLVM's memory SSA tracks the
    /// tag per-load, not per-address.
    pub fn safe_load_i32_from_ptr(&mut self, handle: &str) -> String {
        use crate::types::{I32, I64};
        let is_bad = self.icmp_ult(I64, handle, "4096");
        let handle_ptr = self.inttoptr(I64, handle);
        // Map bad pointers to a known-safe global that contains 0.
        let safe_ptr = {
            let r = self.reg();
            self.push_inst(crate::inst::LlInst::Select {
                dst: r.clone(),
                cond_ty: "i1",
                cond: is_bad.clone(),
                ty: "ptr",
                a: self.counter.null_guard_symbol(),
                b: handle_ptr.clone(),
            });
            r
        };
        // NOTE: must NOT use `!invariant.load` here. This helper is the
        // inline `.length` fast path for Arrays/Strings/Buffers, and
        // `arr.push`/`arr.pop`/`arr.shift`/`arr.unshift` all mutate the
        // u32 at offset 0. With `!invariant.load`, LLVM would forward an
        // earlier load past those calls (per LangRef: invariant.load tells
        // the optimizer the value never changes for the program's
        // lifetime, so loads after a potentially-modifying call get
        // replaced with the cached SSA value). User-visible: after
        // `arr.unshift(x); console.log(arr[0]); arr.shift();
        // console.log(arr.length)` the second length read returned the
        // pre-shift value because of this metadata.
        self.load(I32, &safe_ptr)
    }

    pub fn ptrtoint(&mut self, val: &str, to_ty: LlvmType) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Cast {
            dst: r.clone(),
            op: "ptrtoint",
            from: "ptr",
            v: val.to_string(),
            to: to_ty,
        });
        r
    }

    // -------- Integer arithmetic --------

    pub fn add(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "add",
            pre: "",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn sub(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "sub",
            pre: "",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn mul(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "mul",
            pre: "",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    /// Signed integer remainder. Emitted by the `BinaryOp::Mod` integer
    /// fast path for `<int> % <int>` — avoids the libm `fmod()` call that
    /// `frem double` lowers to on ARM.
    pub fn srem(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "srem",
            pre: "",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    /// Signed integer division. Reserved for future proof-guarded integer
    /// division paths; JS `/` currently lowers through double division.
    pub fn sdiv(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "sdiv",
            pre: "",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn and(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "and",
            pre: "",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn or(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "or",
            pre: "",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn xor(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "xor",
            pre: "",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    /// The count of a JS `<<`, `>>` or `>>>` over an `i32` that is the
    /// operand's ToInt32: its low five bits (ECMA-262 `ℝ(rnum) modulo 32`).
    /// An LLVM shift by a count at or past the width is poison, so every
    /// `i32` shift whose count is not a literal in `0..32` shifts by this.
    /// `PERRY_SHIFT_COUNT_MASK=0` (`off`, `false`) shifts by the operand
    /// itself, as the i32 chains did before (wrong for a count outside
    /// `0..32`: `1 << -1`, `x << 33` in a variable).
    pub fn js_shift_count(&mut self, count: &str) -> String {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let on = *ON.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_SHIFT_COUNT_MASK"));
        if !on || count.parse::<u32>().is_ok_and(|k| k < 32) {
            return count.to_string();
        }
        self.and(crate::types::I32, count, "31")
    }

    pub fn shl(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "shl",
            pre: "",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn ashr(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "ashr",
            pre: "",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    pub fn lshr(&mut self, ty: LlvmType, a: &str, b: &str) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Bin {
            dst: r.clone(),
            op: "lshr",
            pre: "",
            ty,
            a: a.to_string(),
            b: b.to_string(),
        });
        r
    }

    // -------- Select --------

    pub fn select(
        &mut self,
        cond_ty: LlvmType,
        cond: &str,
        ty: LlvmType,
        true_val: &str,
        false_val: &str,
    ) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Select {
            dst: r.clone(),
            cond_ty,
            cond: cond.to_string(),
            ty,
            a: true_val.to_string(),
            b: false_val.to_string(),
        });
        r
    }

    // -------- Function calls --------

    /// Invoke-EH (#7302): if a handler scope is active and this callee can
    /// reach `js_throw`, the call must carry the scope's unwind edge —
    /// otherwise a throw beneath it sails PAST this function's handlers (the
    /// IP would sit outside every LSDA call-site range). Returns the
    /// `to`/`unwind` suffix and emits nothing; `None` means "emit a plain
    /// call". The continuation label is emitted by the caller right after
    /// the invoke line — LLVM accepts labels mid-"block" textually, and the
    /// LlBlock keeps appending into the continuation transparently.
    fn eh_invoke_suffix(&mut self, func_name: &str) -> Option<(String, String)> {
        let lpad = self.counter.current_eh_unwind_label()?;
        if crate::eh_mode::nothrow_callee(&self.counter.gc_effects(), func_name) {
            return None;
        }
        let cont = format!("eh.cont{}", self.counter.next());
        Some((cont, lpad))
    }

    /// The `@`-prefixed `JsFunctionInfo` of the JS body `body`, the operand
    /// every function-object allocation passes (`crate::fn_info`). Recorded,
    /// so the module emits (or declares) it.
    pub fn fn_info_ref(&self, body: &str) -> String {
        self.counter.fn_info_ref(body)
    }

    /// The body-kind flags recorded for the JS body `body` so far.
    pub(crate) fn fn_info_flags(&self, body: &str) -> u32 {
        self.counter.fn_info_flags(body)
    }

    /// Record a fact about `body`, a JS body this module defines, in its
    /// `JsFunctionInfo`.
    pub(crate) fn note_fn_info(
        &self,
        body: &str,
        note: impl FnOnce(&mut crate::fn_info::FnInfoFacts),
    ) {
        self.counter.note_fn_info(body, note);
    }

    /// R-RELEASE-ENTRY: the call of [`crate::gc_call_effects::NATIVE_ENTRY`]
    /// directly before a call of `func_name` when that call enters native
    /// code that may create a native cell (`GcEffects::enters_native_birth`). Part of the
    /// same call for every judgement the block keeps (the entry runs nothing
    /// the call itself could not run). It cannot unwind (`extern "C"`), so it
    /// is a plain call inside a handler scope too.
    fn native_entry_before(&mut self, func_name: &str) {
        if self.counter.gc_effects().enters_native_birth(func_name) {
            self.native_entry();
        }
    }

    /// The release point itself (targets that collect at any allocation;
    /// nothing elsewhere, the runtime's side is empty there), for a call
    /// whose symbol no table can speak for: a native library of the program.
    pub(crate) fn native_entry(&mut self) {
        if !crate::codegen::helpers::any_allocation_collects() {
            return;
        }
        self.push_inst(crate::inst::LlInst::Call {
            dst: None,
            ret: "void",
            callee: crate::gc_call_effects::NATIVE_ENTRY.to_string(),
            args: Vec::new(),
            cconv: None,
            gc_leaf: false,
            no_inline: false,
            cold: false,
            frame: None,
        });
    }

    #[track_caller]
    pub fn call(&mut self, ret_ty: LlvmType, func_name: &str, args: &[(LlvmType, &str)]) -> String {
        self.call_with_gc_leaf(ret_ty, func_name, args, false, false)
    }

    /// Direct-call counterpart of [`Self::call_indirect_gc_leaf`].
    #[track_caller]
    pub fn call_gc_leaf(
        &mut self,
        ret_ty: LlvmType,
        func_name: &str,
        args: &[(LlvmType, &str)],
    ) -> String {
        self.call_with_gc_leaf(ret_ty, func_name, args, true, false)
    }

    /// Call an already selected cold body without copying it into this site.
    #[track_caller]
    pub fn call_noinline(
        &mut self,
        ret_ty: LlvmType,
        func_name: &str,
        args: &[(LlvmType, &str)],
    ) -> String {
        self.call_with_gc_leaf(ret_ty, func_name, args, false, true)
    }

    #[track_caller]
    fn call_with_gc_leaf(
        &mut self,
        ret_ty: LlvmType,
        func_name: &str,
        args: &[(LlvmType, &str)],
        gc_leaf: bool,
        no_inline: bool,
    ) -> String {
        let fallback = crate::fallback_diag::record(&self.label, func_name);
        if let Some((guid, index)) = fallback {
            self.emit_raw(crate::fallback_diag::probe(guid, index, func_name));
        }
        self.dirty_revalidations_before_call(Some(func_name));
        // #835 + #846: record this emission against the FFI provenance
        // registry. The driver consults the registry after all per-module
        // codegen finishes to auto-link the providing crate.
        crate::ext_registry::record_ffi_call(func_name);
        if !gc_leaf {
            self.native_entry_before(func_name);
        }
        let r = self.reg();
        // #8175: a `preserve_nonecc` callee (recursion-participating spec
        // clone) must be called with its own convention — on the invoke arm
        // exactly as on the plain-call arm, since a mismatch is UB.
        let cconv = self
            .counter
            .callee_preserve_none(func_name)
            .then_some(crate::inst::PRESERVE_NONE_CC)
            .or_else(|| crate::expr::inline_birth::calling_convention(func_name));
        // Invoke-EH (#7302): inside a handler scope, throw-capable calls
        // carry the unwind edge. The invoke + inline continuation label ride
        // the Raw escape hatch; the native-construction backend bails on
        // personality-carrying modules (see codegen/mod.rs) until its line
        // reader learns invoke.
        if let Some((cont, lpad)) = self.eh_invoke_suffix(func_name) {
            let arg_str = format_args(args);
            let cc = cconv.map(|c| format!("{c} ")).unwrap_or_default();
            let inline_attr = if no_inline { " noinline" } else { "" };
            let leaf_attr = if gc_leaf { " \"gc-leaf-function\"" } else { "" };
            let cold_attr = self.site_attrs();
            // `nothrow_callee` keeps intrinsics and directives out of this
            // path, so `cold` here never lands on one of them.
            debug_assert!(
                cold_attr.is_empty() || !crate::gc_call_effects::site_never_cold(func_name)
            );
            self.emit(format!(
                "{} = invoke {}{} @{}({}){}{}{} to label %{} unwind label %{}",
                r, cc, ret_ty, func_name, arg_str, cold_attr, inline_attr, leaf_attr, cont, lpad
            ));
            self.emit_inline_label(&cont);
        } else {
            self.push_inst(crate::inst::LlInst::Call {
                dst: Some(r.clone()),
                ret: ret_ty,
                callee: func_name.to_string(),
                args: args.iter().map(|(t, v)| (*t, v.to_string())).collect(),
                cconv,
                gc_leaf,
                no_inline,
                cold: false,
                frame: None,
            });
        }
        if let Some((guid, index)) = fallback {
            let _ = (guid, index);
            self.emit_raw("; perryfb_end".to_string());
        }
        self.keep_byte_owners_after_call(Some(func_name));
        self.refresh_ta_holds_after_call(Some(func_name));
        r
    }

    #[track_caller]
    pub fn call_void(&mut self, func_name: &str, args: &[(LlvmType, &str)]) {
        let fallback = crate::fallback_diag::record(&self.label, func_name);
        if let Some((guid, index)) = fallback {
            self.emit_raw(crate::fallback_diag::probe(guid, index, func_name));
        }
        self.dirty_revalidations_before_call(Some(func_name));
        // #835 + #846: same registry hook as `call` — see comment there.
        crate::ext_registry::record_ffi_call(func_name);
        self.native_entry_before(func_name);
        self.counter
            .note_shadow_slot_write(func_name, args.get(1).map(|(_, v)| *v));
        let cconv = self
            .counter
            .callee_preserve_none(func_name)
            .then_some(crate::inst::PRESERVE_NONE_CC)
            .or_else(|| crate::expr::inline_birth::calling_convention(func_name));
        if let Some((cont, lpad)) = self.eh_invoke_suffix(func_name) {
            let arg_str = format_args(args);
            let cc = cconv.map(|c| format!("{c} ")).unwrap_or_default();
            let cold_attr = self.site_attrs();
            debug_assert!(
                cold_attr.is_empty() || !crate::gc_call_effects::site_never_cold(func_name)
            );
            self.emit(format!(
                "invoke {}void @{}({}){} to label %{} unwind label %{}",
                cc, func_name, arg_str, cold_attr, cont, lpad
            ));
            self.emit_inline_label(&cont);
        } else {
            self.push_inst(crate::inst::LlInst::Call {
                dst: None,
                ret: "void",
                callee: func_name.to_string(),
                args: args.iter().map(|(t, v)| (*t, v.to_string())).collect(),
                cconv,
                gc_leaf: false,
                no_inline: false,
                cold: false,
                frame: None,
            });
        }
        if let Some((guid, index)) = fallback {
            let _ = (guid, index);
            self.emit_raw("; perryfb_end".to_string());
        }
        self.keep_byte_owners_after_call(Some(func_name));
        self.refresh_ta_holds_after_call(Some(func_name));
    }

    /// Empty inline-asm barrier (`call void asm sideeffect "", ""()`).
    /// Emits zero machine instructions but is opaque to the optimizer:
    /// LLVM's loop-deletion / IndVarSimplify cannot prove the surrounding
    /// loop has no observable effect, so the loop is preserved end-to-end
    /// instead of being folded to its closed-form result. Used by
    /// `lower_for` on bodies that would otherwise be eliminated (e.g.
    /// `for (let i=0;i<N;i++) sum+=1;` between two `Date.now()` calls —
    /// issue #74).
    pub fn asm_sideeffect_barrier(&mut self) {
        self.push_inst(crate::inst::LlInst::AsmBarrier);
    }

    pub fn call_indirect(
        &mut self,
        ret_ty: LlvmType,
        fn_ptr: &str,
        args: &[(LlvmType, &str)],
    ) -> String {
        self.call_indirect_with_gc_leaf(ret_ty, fn_ptr, args, false)
    }

    /// Emit an indirect call whose caller-side native GC values need not be
    /// relocated across the call. The target may still collect, so this must
    /// only be used when every collecting return path makes those values dead.
    pub fn call_indirect_gc_leaf(
        &mut self,
        ret_ty: LlvmType,
        fn_ptr: &str,
        args: &[(LlvmType, &str)],
    ) -> String {
        self.call_indirect_with_gc_leaf(ret_ty, fn_ptr, args, true)
    }

    fn call_indirect_with_gc_leaf(
        &mut self,
        ret_ty: LlvmType,
        fn_ptr: &str,
        args: &[(LlvmType, &str)],
        gc_leaf: bool,
    ) -> String {
        self.dirty_revalidations_before_call(None);
        let r = self.reg();
        // Indirect targets (closures, method pointers) can always throw.
        if let Some(lpad) = self.counter.current_eh_unwind_label() {
            let arg_str = format_args(args);
            let cont = format!("eh.cont{}", self.counter.next());
            let leaf_attr = if gc_leaf { " \"gc-leaf-function\"" } else { "" };
            let cold_attr = self.site_attrs();
            self.emit(format!(
                "{} = invoke {} {}({}){}{} to label %{} unwind label %{}",
                r, ret_ty, fn_ptr, arg_str, cold_attr, leaf_attr, cont, lpad
            ));
            self.emit_inline_label(&cont);
        } else {
            self.push_inst(crate::inst::LlInst::CallIndirect {
                dst: r.clone(),
                ret: ret_ty,
                fptr: fn_ptr.to_string(),
                args: args.iter().map(|(t, v)| (*t, v.to_string())).collect(),
                gc_leaf,
                cold: false,
                frame: None,
            });
        }
        self.keep_byte_owners_after_call(None);
        self.refresh_ta_holds_after_call(None);
        r
    }

    // -------- Control flow --------

    pub fn br(&mut self, target: &str) {
        self.push_inst(crate::inst::LlInst::Br {
            label: target.to_string(),
            meta: None,
        });
        self.terminated = true;
    }

    /// `br` that closes a loop iteration: the latch of a loop the
    /// compiler-output proofs name in optimized IR (see
    /// [`crate::inst::BranchMeta`]). `None` is a plain `br`.
    pub fn br_latch(&mut self, target: &str, tag: Option<crate::inst::LoopTag>) {
        self.push_inst(crate::inst::LlInst::Br {
            label: target.to_string(),
            meta: latch_meta(tag),
        });
        self.terminated = true;
    }

    /// The conditional latch of a bottom-tested loop (`do … while`).
    pub fn cond_br_latch(
        &mut self,
        cond: &str,
        true_label: &str,
        false_label: &str,
        tag: Option<crate::inst::LoopTag>,
    ) {
        self.push_inst(crate::inst::LlInst::CondBr {
            cond: cond.to_string(),
            t: true_label.to_string(),
            f: false_label.to_string(),
            meta: latch_meta(tag),
        });
        self.terminated = true;
    }

    /// The admission branch of a byte-view-versioned loop (true = the native
    /// fast copy, false = the original copy), marked for the proofs.
    pub fn cond_br_byte_view_version(&mut self, cond: &str, fast: &str, original: &str) {
        self.push_inst(crate::inst::LlInst::CondBr {
            cond: cond.to_string(),
            t: fast.to_string(),
            f: original.to_string(),
            meta: Some(Box::new(crate::inst::BranchMeta {
                byte_view_version: true,
                ..Default::default()
            })),
        });
        self.terminated = true;
    }

    /// A branch with exactly one successor that the emitter created as its
    /// own slow arm (`FnCtx::new_cold_block`) marks that side unlikely, so
    /// LLVM's block frequencies (placement, spill and split decisions, the
    /// frame-home price) do not weigh a guard miss or a generic fallback as
    /// if it ran half the time.
    /// This block is a slow arm the emitter created itself.
    pub(crate) fn mark_cold_arm(&self) {
        self.counter.mark_cold_arm(&self.label);
    }

    /// Whether calls emitted into this block carry `cold`: the block is a
    /// slow arm ([`Self::mark_cold_arm`]) and cold paths are stated
    /// (`PERRY_COLD_PATHS`).
    fn cold_call_sites(&self) -> bool {
        self.counter.is_cold_arm(&self.label) && crate::module::cold_paths_enabled()
    }

    /// What [`Self::push_inst`] states at a call, for an `invoke` line.
    fn site_attrs(&self) -> String {
        let cold = if self.cold_call_sites() { " cold" } else { "" };
        let frame = self.counter.copied_frame();
        let frame = frame.map(|f| crate::inst::copied_frame_attr(&f));
        format!("{cold}{}", frame.unwrap_or_default())
    }

    pub fn cond_br(&mut self, cond: &str, true_label: &str, false_label: &str) {
        let cold_true = self.counter.is_cold_arm(true_label);
        let meta = (cold_true != self.counter.is_cold_arm(false_label)).then(|| {
            Box::new(crate::inst::BranchMeta {
                cold_arm: Some(cold_true),
                ..Default::default()
            })
        });
        self.push_inst(crate::inst::LlInst::CondBr {
            cond: cond.to_string(),
            t: true_label.to_string(),
            f: false_label.to_string(),
            meta,
        });
        self.terminated = true;
    }

    pub fn ret(&mut self, ty: LlvmType, val: &str) {
        self.push_inst(crate::inst::LlInst::Ret {
            ty,
            val: val.to_string(),
        });
        self.terminated = true;
    }

    pub fn ret_void(&mut self) {
        self.push_inst(crate::inst::LlInst::RetVoid);
        self.terminated = true;
    }

    pub fn unreachable(&mut self) {
        self.push_inst(crate::inst::LlInst::Unreachable);
        self.terminated = true;
    }

    // -------- GEP / Phi --------

    pub fn gep(&mut self, base_ty: LlvmType, ptr: &str, indices: &[(LlvmType, &str)]) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Gep {
            dst: r.clone(),
            inbounds: false,
            ty: base_ty,
            ptr: ptr.to_string(),
            idxs: indices.iter().map(|(t, v)| (*t, v.to_string())).collect(),
        });
        r
    }

    /// `getelementptr inbounds` — asserts the result stays within the
    /// allocation, enabling LLVM's SCEV and alias analysis to reason about
    /// the pointer provenance. Critical for loop vectorization: the
    /// LoopVectorizer refuses to auto-vectorize memory accesses through
    /// bare `inttoptr` because it can't identify the array bounds.
    pub fn gep_inbounds(
        &mut self,
        base_ty: LlvmType,
        ptr: &str,
        indices: &[(LlvmType, &str)],
    ) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Gep {
            dst: r.clone(),
            inbounds: true,
            ty: base_ty,
            ptr: ptr.to_string(),
            idxs: indices.iter().map(|(t, v)| (*t, v.to_string())).collect(),
        });
        r
    }

    /// Add one incoming `(value, label)` edge to the phi defining `dst` in
    /// this block, for an edge whose block is emitted after the phi (a back
    /// edge into an earlier block). False when no such phi exists.
    pub fn add_phi_incoming(&mut self, dst: &str, value: &str, label: &str) -> bool {
        for inst in &mut self.instructions {
            if let crate::inst::LlInst::Phi { dst: d, pairs, .. } = inst
                && d == dst
            {
                pairs.push((value.to_string(), label.to_string()));
                return true;
            }
        }
        false
    }

    pub fn phi(&mut self, ty: LlvmType, incoming: &[(&str, &str)]) -> String {
        let r = self.reg();
        self.push_inst(crate::inst::LlInst::Phi {
            dst: r.clone(),
            ty,
            pairs: incoming
                .iter()
                .map(|(v, l)| (v.to_string(), l.to_string()))
                .collect(),
        });
        r
    }

    pub fn to_ir(&self) -> String {
        let mut out = String::with_capacity(
            self.instructions
                .iter()
                .map(|l| l.text_len() + 1)
                .sum::<usize>()
                + self.label.len()
                + 2,
        );
        out.push_str(&self.label);
        out.push_str(":\n");
        for (i, inst) in self.instructions.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            inst.render_into(&mut out);
        }
        out
    }
}

fn format_args(args: &[(LlvmType, &str)]) -> String {
    args.iter()
        .map(|(t, v)| format!("{} {}", t, v))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
#[path = "block_tests.rs"]
mod tests;

fn latch_meta(tag: Option<crate::inst::LoopTag>) -> Option<Box<crate::inst::BranchMeta>> {
    tag.map(|tag| {
        Box::new(crate::inst::BranchMeta {
            loop_tag: Some(tag),
            ..Default::default()
        })
    })
}

mod owned;
pub(crate) use owned::OwnedBlock;
pub(crate) use reg_counter::OwnedCounter;
