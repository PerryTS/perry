//! LLVM IR function builder.
//!
//! Port of `anvil/src/llvm/function.ts`. A function owns a `RegCounter` shared
//! by all its blocks (see `block.rs`), an ordered list of blocks, and emits
//! itself as an LLVM `define` when serialized.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use crate::block::{FpFlags, LlBlock, RegCounter};
use crate::types::LlvmType;

/// Precise GC roots lowered onto the native frame (statepoints / RS4GC,
/// #7173 / #7174). A sibling file only because of the 2,000-line cap.
mod precise_roots;

/// The parsed form of a function's text the passes of [`TextFinish`] share.
pub(crate) mod ir_line;

/// #10463: the entry-block `alloca` invariant, enforced on the final stream.
mod entry_allocas;

mod proof_dominance;

#[cfg(any(test, feature = "testing"))]
pub(crate) use precise_roots::root_box_operand;
#[cfg(test)]
pub(crate) use precise_roots::ROOT_BOX;
pub(crate) use precise_roots::{
    check_root_boxes_left, lower_root_boxes_text, root_box, root_boxes_left_text,
};
use precise_roots::{lower_precise_roots_to_native_stack, retype_landing_pads_for_statepoints};

/// The intrinsic [`LlFunction::entry_tls_address`] calls, for a thread-local
/// global in address space 0.
pub const TLS_ADDRESS_INTRINSIC: &str = "llvm.threadlocal.address.p0";

mod spooled_body;

/// A size-based decision made after worker-local operands acquire their
/// serial spellings. Symbol digit counts are part of the existing IR budget.
/// `closed_target` decides `closed_target_preinline` instead of the
/// pre-statepoint admission. A `SelfBody` admission is a guarded body under
/// `preinline_growth`; an `OtherBody` one is a wrapper and is not, exactly as
/// the serial path marks them.
pub(crate) enum PreinlineAfterNaming {
    SelfBody {
        statements: usize,
        name_bytes: usize,
        closed_target: bool,
    },
    OtherBody {
        statements: usize,
        symbol: String,
        closed_target: bool,
    },
}

/// The attribute of a function that owns a JS stack frame
/// ([`LlFunction::js_frame`]).
pub(crate) const JS_FRAME_ATTR: &str = "perry-js-frame";

/// On a call of statements copied from another function by the HIR inliner:
/// that function, whose frame `err.stack` lists in front of the caller's
/// (`inprocess/inline_frames.rs`).
pub(crate) const COPIED_FRAME_ATTR: &str = "perry-copied-frame";

/// The attribute of a function whose calls in tail position may drop its
/// frame (`inprocess::tail_calls`): every function of a `--platform bun`
/// compile, as in JavaScriptCore. Node has no proper tail calls.
pub(crate) const PROPER_TAIL_CALLS_ATTR: &str = "perry-proper-tail-calls";

static PROPER_TAIL_CALLS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Set by the driver before module codegen; part of the object-cache key.
pub fn set_program_proper_tail_calls(on: bool) {
    PROPER_TAIL_CALLS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// See [`set_program_proper_tail_calls`].
pub fn program_proper_tail_calls() -> bool {
    PROPER_TAIL_CALLS.load(std::sync::atomic::Ordering::Relaxed)
}

pub struct LlFunction {
    pub name: String,
    pub return_type: LlvmType,
    pub params: Vec<(LlvmType, String)>,
    /// Optional LLVM linkage string, e.g. `"internal"` or `"private"`. Empty
    /// string means external (default) linkage.
    pub linkage: String,
    /// When true, emit `alwaysinline` attribute. Forces LLVM to inline this
    /// function at every call site, subject to the generated-body size budget,
    /// exposing integer operations to the caller's optimizer context (critical
    /// for vectorization of clamp patterns).
    pub force_inline: bool,
    /// Admit this function to the unconditional inliner that runs before
    /// RewriteStatepointsForGC. RS4GC turns calls into statepoints, after
    /// which LLVM cannot honor `alwaysinline`; keeping this separate from the
    /// general small-function policy gives the early pass an explicit code-size
    /// budget instead of activating every historical hint at once.
    pub pre_statepoint_inline: bool,
    preinline_after_naming: Option<PreinlineAfterNaming>,
    /// This admission belongs to the receiver/closed-target/ConstFn cost
    /// policy. Numeric/index ABI adapters have their own admission contracts;
    /// the final guarded-growth gate may revoke only this policy's decisions.
    pub guarded_preinline: bool,
    /// A specialized clone or its entry admitted to the early inliner by its
    /// size alone. Inlining removes its physical frame, so
    /// `closed_targets::apply` keeps the admission only when the body is
    /// frame-silent (`gc_call_effects::frame_silent_functions`): an `Error`
    /// created in or below it would otherwise lose this function's frame.
    pub frame_gated_preinline: bool,
    /// A body whose callers pass it a constant (a counted `arguments` body):
    /// like `frame_gated_preinline`, inlining it is allowed only when the body
    /// is frame-silent; otherwise `closed_targets::apply` makes it `no_inline`.
    pub frame_gated_inline: bool,
    /// This lowered method body fits the guarded-specialization inline budget.
    /// It joins the early inliner only when the facts prove a call site closed
    /// over it (`codegen/closed_targets.rs`).
    pub closed_target_preinline: bool,
    /// R-INLINE-PAYS: only inline-frame chains admit this body to the early
    /// inliner (`closed_targets::apply`), so it carries `"perry-inline-pays"`
    /// and `inline_frames::prepare` keeps only the inline sites that pay.
    pub inline_pays: bool,
    /// The bodies the facts close this function's call sites over
    /// (`codegen/closed_targets.rs`). It travels with the function, so a body
    /// lowered on a callable worker reports its sites like any other.
    pub(crate) closed_callees: Vec<String>,
    /// When true, keep a small routing wrapper as an optimization boundary.
    /// Used when inlining would duplicate guarded fast/fallback call graphs.
    pub no_inline: bool,
    /// Preserve logical recursion, physical frames and stack-limit checks.
    pub disable_tail_calls: bool,
    /// The module links the runtime's NaN-box operand table into the same
    /// image, so the backend may read 64-bit NaN-box operands from it
    /// (`inprocess/nanbox_operands.rs`); rendered as the
    /// `"perry-nanbox-operands"` attribute on the define line, so the IR
    /// states it for the emitter that runs on another thread.
    pub nanbox_operands: bool,
    /// The function runs when its module starts: a module initializer, its
    /// evaluation record and body, the module's string and literal setup, the
    /// program entry. Rendered as the `"perry-startup"` attribute
    /// ([`crate::function_order::STARTUP_ATTR`]); the layout pass places these
    /// functions and their direct callees in the program's start run, so the
    /// code a program runs at start lies together instead of in every module's
    /// stretch of the text (`inprocess::function_layout`).
    pub startup: bool,
    /// The function is a continuation the async or generator transform made
    /// of its wrapper's body (the state machine the wrapper's closure runs).
    /// Rendered as the `"perry-continuation"` attribute
    /// ([`crate::function_order::CONTINUATION_ATTR`]): a wrapper in the start
    /// run reaches its body through the closure it creates, not a call, and
    /// the layout pass places that body in the run beside it.
    pub continuation: bool,
    /// The function is the lowering of a JS body (a function, method,
    /// closure or module body: one that an `FnCtx` lowered), so a call of it
    /// is one JS call and it owns that call's stack frame. Everything else
    /// codegen defines (a boxed entry, a guarded trampoline, a forwarder, a
    /// helper) runs on behalf of a body's call and has no frame of its own.
    /// Rendered as the [`JS_FRAME_ATTR`] attribute, which R-INLINE-FRAMES
    /// reads (`inprocess/inline_frames.rs`): an inline chain lists bodies.
    pub js_frame: bool,
    /// When true (and `force_inline` is not), emit the `inlinehint` attribute.
    /// Unlike `alwaysinline`, `inlinehint` only *raises* LLVM's inline
    /// threshold for this callee — LLVM keeps its `-O3` growth budget and can
    /// still decline to inline into cold / many call sites. Set for small
    /// functions with a hot (in-loop) call site so a bit-mixer-style kernel
    /// gets inlined into its loop without the binary-size blowup an
    /// unconditional `alwaysinline` threshold bump causes. See the
    /// inline-hot-small heuristic in `codegen/function.rs`. `alwaysinline`
    /// already implies the hint, so the two are never emitted together.
    pub inline_hint: bool,
    /// #7834: `collectors::collect_hot_loop_callees` admitted this function —
    /// it has at least one direct call site inside a LOOP and at most
    /// `inline_hot_small_max_call_sites` call sites in the whole module.
    ///
    /// Not the same question as [`Self::inline_hint`], which is that set
    /// INTERSECTED with a body-length window and with "not already
    /// `alwaysinline`". A ≤8-statement function is `alwaysinline` and therefore
    /// never hinted, yet it is exactly the shape whose body ends up executing
    /// once per loop iteration — `cycles.ts`'s `makeCycle`. Sites that want
    /// "is this code hot?" rather than "should LLVM's threshold move?" read
    /// this.
    pub hot_loop_callee: bool,
    /// A verified numeric indexed region supplies its own storage/range/effect
    /// proofs. Let LLVM optimize its counted loops for execution rather than
    /// applying the default application-size policy to the containing body.
    pub has_indexed_owner_region: bool,
    /// The miss paths of the indexed-owner regions: the block each is entered
    /// through, and the blocks made while it was lowered
    /// (`expr::stack_guard`).
    pub region_miss_paths: Vec<(usize, std::ops::Range<usize>)>,
    /// The private resumption ABI denotes a protocol continuation. Optimize
    /// its dispatch/loops for execution, while honoring explicit minsize.
    pub private_resume_entry: bool,
    /// #7871: `collectors::collect_alloc_hot_functions` admitted this function
    /// — it has an in-loop direct call site (uncapped) or calls itself. Read
    /// ONLY by `lower_call/new_alloc.rs::new_site_is_in_loop`; it must not be
    /// used to widen `inline_hint`, whose anti-bloat cap is the whole reason
    /// the two sets are separate.
    pub alloc_hot: bool,
    /// Invoke-EH (#7302): this function contains landing pads, so its
    /// `define` line must carry `personality ptr @perry_eh_personality`. Set
    /// by the try/async-boundary dispatch. Perry's own personality on native
    /// targets (#7354), `__gxx_wasm_personality_v0` on wasm32.
    pub personality: Option<&'static str>,
    /// The module publishes a named `JsFunctionInfo` for this body (its
    /// function-metadata owner lists it): on x86_64 Linux it is placed in the
    /// JS text section, the range the `Error` capture keeps frames of
    /// (`helpers::js_text_section`). Set by `emit_fn_infos`.
    pub js_text: bool,
    blocks: Vec<LlBlock>,
    spooled_body: Option<spooled_body::SpooledBody>,
    spool_finalizing: Rc<std::cell::Cell<bool>>,
    block_counter: u32,
    reg_counter: Rc<RegCounter>,
    fp_flags: FpFlags,
    /// Allocas hoisted to the function entry block. These are emitted at
    /// the very top of block 0 at IR-serialization time, so they dominate
    /// every use everywhere in the function.
    ///
    /// LLVM convention is that all `alloca` instructions live in the
    /// function entry block — that way the slot pointer is in scope from
    /// every reachable basic block. Putting an alloca inside an `if` arm
    /// works only when its uses are also in that arm; the moment a closure
    /// captures the slot from a sibling branch (or any code reached after
    /// the if-merge), we get "Instruction does not dominate all uses" from
    /// the LLVM verifier.
    ///
    /// Use `LlFunction::alloca_entry(ty)` to allocate; the helper bumps
    /// the shared register counter so the returned `%r<N>` name is unique
    /// function-wide, then appends `"  %r<N> = alloca <ty>"` to this list.
    /// `to_ir()` prepends the list to entry-block instructions in order.
    entry_allocas: Vec<String>,
    /// The function's one buffer of staged `double` values (register, the
    /// largest count requested). See [`LlFunction::acquire_staging_values`].
    staging_values: Option<(String, usize)>,
    /// Whether a site currently holds `staging_values`.
    staging_values_held: bool,
    /// Hoisted setup instructions (loads, stores, calls) that must run
    /// AFTER the entry block's "init prelude" — `js_gc_init` and the
    /// `__perry_init_strings_*` calls — but BEFORE any user code, so
    /// they dominate every reachable use yet see the up-to-date module
    /// state. Used by the inline-allocator hoist for per-class
    /// `keys_array` global loads: the global is populated by
    /// `__perry_init_strings_*`, so loading it at the very top of the
    /// entry block (in `entry_allocas`) reads zero. Splicing the load
    /// in just after the init calls fixes that without losing the
    /// loop-invariant hoisting benefit on the hot allocation path.
    ///
    /// `to_ir()` splices these instructions into block 0 at the
    /// `entry_init_boundary` instruction index. If no boundary is set
    /// (e.g. user functions, which have no init prelude), they are
    /// emitted immediately after entry allocas and before the first
    /// block instruction so the dominance guarantee still holds.
    entry_post_init_setup: Vec<String>,
    /// Index in block 0's instruction list where `entry_post_init_setup`
    /// should be spliced in. Set by `mark_entry_init_boundary` after
    /// the init prelude has been emitted; left as `None` for functions
    /// with no init prelude.
    entry_init_boundary: Option<usize>,
    /// Shadow-stack frame slot (gen-GC Phase A sub-phase 2). When
    /// `Some(slot_reg)`, `to_ir()` rewrites every `ret` in the
    /// function body to call `js_shadow_frame_pop` first, reading
    /// the frame handle stored at `slot_reg`. The push is emitted by
    /// either `enable_shadow_frame` (top of entry) or
    /// `enable_post_init_shadow_frame` (after the entry init prelude).
    ///
    /// `None` means no shadow frame — `ret` instructions pass
    /// through unchanged. Currently gated per-function so we can
    /// land wiring incrementally (e.g. just `main`) before
    /// flipping the default across every user function.
    shadow_frame_slot: Option<String>,
    /// Entry alloca holding this thread's `ShadowStackState` address, so the
    /// inline slot stores (#7088) can address the buffer without a per-store
    /// thread-local lookup. Set alongside `shadow_frame_slot`.
    shadow_state_slot: Option<String>,
    /// Whether shadow-frame emission was requested for this function at all
    /// (i.e. `enable_shadow_frame` / `enable_post_init_shadow_frame` ran).
    ///
    /// Distinct from `shadow_frame_slot.is_some()`: a function whose locals
    /// were all proven non-pointer requests a frame but gets none, because a
    /// zero-slot frame is pure overhead. `reserve_shadow_slot` needs to tell
    /// that case (grow it — there is now something to root) apart from "the
    /// shadow stack is switched off for this build" (do nothing).
    shadow_frame_requested: bool,
    /// Which region the frame push belongs in — `entry_post_init_setup` when
    /// `enable_post_init_shadow_frame` was used, `entry_allocas` otherwise.
    /// Remembered so a lazily-created frame lands where the eager one would.
    shadow_frame_post_init_region: bool,
    /// Where the emitted `js_shadow_frame_push` line lives, so its slot count
    /// can be rewritten when lowering discovers a root the pre-lowering
    /// pointer analysis could not see (#6968: scalar-replaced object fields
    /// and array elements, which have no HIR local of their own).
    shadow_frame_push: Option<ShadowFramePush>,
    /// Slot count currently baked into that push line.
    shadow_frame_slot_count: u32,
    /// Research backend: preserve the existing precise-root slot numbering,
    /// but encode the slots in LLVM stack maps instead of allocating a
    /// parallel runtime shadow frame.
    stack_map_requested: bool,
    /// Logical root slots reserved by the existing liveness analysis. The
    /// final IR pass resolves these indices to the native allocas named by
    /// `js_shadow_slot_bind` calls, removes the calls, and emits stack maps.
    stack_map_slot_count: u32,
    /// #10663: outline this function's static-key store inline caches at
    /// sites outside any loop (`expr/put_value_store_ic.rs`). Set for a body
    /// with so many once-per-call stores that the inline caches' code
    /// dominates it (`codegen/helpers::decide_straight_line_store_outline`).
    outline_straight_line_store_ics: bool,
    /// Runtime hooks emitted immediately before each non-pointer `ret`.
    /// Entry/module-init functions use this for process-level diagnostics
    /// that must run regardless of which block reaches the normal epilogue.
    pre_return_void_calls: Vec<String>,
    /// [`Self::pre_return_void_calls`] with the `i32` a slot of this frame holds.
    pre_return_calls_with: Vec<(String, String)>,
    /// Thread-local globals whose current-thread address this function has
    /// already computed in its entry block, with the SSA register holding it
    /// (see [`Self::entry_tls_address`]).
    entry_tls_addresses: Vec<(String, String, bool)>,
}

/// Render the frame-push instruction. Kept in one place so the eager
/// emission and the later count rewrite cannot drift.
///
/// `js_shadow_frame_enter` is `js_shadow_frame_push` returning the address of
/// this thread's `ShadowStackState` instead of the frame handle, so the inline
/// slot stores (#7088) get their base pointer without a second thread-local
/// lookup. The handle the matching pop needs is recovered from the state by
/// [`shadow_frame_handle_lines`] — `handle == frame_top - HEADER_SLOTS` — so
/// the pop side is untouched.
fn shadow_frame_push_line(state_reg: &str, slot_count: u32) -> String {
    format!(
        "  {} = call ptr @js_shadow_frame_enter(i32 {})",
        state_reg, slot_count
    )
}

/// The lines following the push: stash the state pointer for the inline slot
/// stores, then recover the frame handle from `ShadowStackState::frame_top`.
///
/// Offsets mirror `perry_runtime::gc::roots::SHADOW_STATE_FRAME_TOP_OFFSET`
/// and `SHADOW_STACK_HEADER_SLOTS`; `perry`'s `shadow_layout_contract` test
/// pins them to the runtime's.
fn shadow_frame_handle_lines(
    state_reg: &str,
    state_slot: &str,
    handle_slot: &str,
    top_ptr_reg: &str,
    top_reg: &str,
    handle_reg: &str,
) -> Vec<String> {
    use crate::expr::shadow_inline::{SHADOW_STACK_HEADER_SLOTS, SHADOW_STATE_FRAME_TOP_OFFSET};
    if crate::codegen::helpers::ilp32_target() {
        // ILP32 (wasm32 WASI, #11378): `ShadowStackState`'s words are 4
        // bytes, so `frame_top` is the fourth-byte-aligned word at 3 * 4 and
        // is widened to the i64 handle every other use expects.
        let top32 = format!("{top_reg}.w");
        return vec![
            format!("  store ptr {}, ptr {}", state_reg, state_slot),
            format!(
                "  {} = getelementptr inbounds i8, ptr {}, i64 12",
                top_ptr_reg, state_reg
            ),
            format!("  {} = load i32, ptr {}", top32, top_ptr_reg),
            format!("  {} = zext i32 {} to i64", top_reg, top32),
            format!(
                "  {} = sub i64 {}, {}",
                handle_reg, top_reg, SHADOW_STACK_HEADER_SLOTS
            ),
            format!("  store i64 {}, ptr {}", handle_reg, handle_slot),
        ];
    }
    vec![
        format!("  store ptr {}, ptr {}", state_reg, state_slot),
        format!(
            "  {} = getelementptr inbounds i8, ptr {}, i64 {}",
            top_ptr_reg, state_reg, SHADOW_STATE_FRAME_TOP_OFFSET
        ),
        format!("  {} = load i64, ptr {}", top_reg, top_ptr_reg),
        format!(
            "  {} = sub i64 {}, {}",
            handle_reg, top_reg, SHADOW_STACK_HEADER_SLOTS
        ),
        format!("  store i64 {}, ptr {}", handle_reg, handle_slot),
    ]
}

/// Location of a function's `js_shadow_frame_push` line, so its slot-count
/// operand can be rewritten in place after the fact.
struct ShadowFramePush {
    /// `true` when the line lives in `entry_post_init_setup` rather than
    /// `entry_allocas`.
    post_init: bool,
    /// Index of the line within that region.
    line_idx: usize,
    /// The push line plus the state/handle lines after it.
    line_count: usize,
    /// SSA register the push result is assigned to, needed to re-render.
    handle_reg: String,
}

impl LlFunction {
    /// Mark this function as the lowering of a JS body ([`Self::js_frame`]):
    /// what every `FnCtx` is built over.
    pub(crate) fn owning_js_frame(&mut self) -> &mut Self {
        self.js_frame = true;
        self
    }

    pub fn new(
        name: impl Into<String>,
        return_type: LlvmType,
        params: Vec<(LlvmType, String)>,
    ) -> Self {
        Self::new_with_fp_flags(name, return_type, params, FpFlags::default())
    }

    pub fn new_with_fp_flags(
        name: impl Into<String>,
        return_type: LlvmType,
        params: Vec<(LlvmType, String)>,
        fp_flags: FpFlags,
    ) -> Self {
        Self {
            name: name.into(),
            return_type,
            params,
            linkage: String::new(),
            force_inline: false,
            pre_statepoint_inline: false,
            preinline_after_naming: None,
            guarded_preinline: false,
            frame_gated_preinline: false,
            frame_gated_inline: false,
            closed_target_preinline: false,
            inline_pays: false,
            closed_callees: Vec::new(),
            no_inline: false,
            disable_tail_calls: false,
            nanbox_operands: false,
            startup: false,
            continuation: false,
            js_frame: false,
            inline_hint: false,
            hot_loop_callee: false,
            has_indexed_owner_region: false,
            region_miss_paths: Vec::new(),
            private_resume_entry: false,
            alloc_hot: false,
            personality: None,
            js_text: false,
            blocks: Vec::new(),
            spooled_body: None,
            spool_finalizing: Rc::new(std::cell::Cell::new(false)),
            block_counter: 0,
            reg_counter: Rc::new(RegCounter::new()),
            fp_flags,
            entry_allocas: Vec::new(),
            staging_values: None,
            staging_values_held: false,
            entry_post_init_setup: Vec::new(),
            entry_init_boundary: None,
            shadow_frame_slot: None,
            shadow_state_slot: None,
            shadow_frame_requested: false,
            shadow_frame_post_init_region: false,
            shadow_frame_push: None,
            shadow_frame_slot_count: 0,
            stack_map_requested: false,
            stack_map_slot_count: 0,
            outline_straight_line_store_ics: false,
            pre_return_void_calls: Vec::new(),
            pre_return_calls_with: Vec::new(),
            entry_tls_addresses: Vec::new(),
        }
    }

    /// #10663: see [`Self::outlines_straight_line_store_ics`].
    pub fn request_straight_line_store_outline(&mut self) {
        self.outline_straight_line_store_ics = true;
    }

    /// Whether this function's static-key store sites outside every loop take
    /// the outlined `js_put_value_set_packed_miss` call instead of the inline
    /// cache (#10663).
    pub fn outlines_straight_line_store_ics(&self) -> bool {
        self.outline_straight_line_store_ics
    }

    pub fn enable_shadow_frame(&mut self, slot_count: u32) {
        self.enable_shadow_frame_inner(slot_count, false);
    }

    /// Enable shadow-stack frame emission for entry/module-init functions
    /// whose first block contains runtime init prelude calls. The handle slot
    /// still lives in `entry_allocas` so it dominates all returns, but the
    /// `js_shadow_frame_push` call runs through `entry_post_init_setup`, after
    /// `mark_entry_init_boundary()` has marked `js_gc_init` / string-init
    /// completion and before any top-level user code is lowered.
    pub fn enable_post_init_shadow_frame(&mut self, slot_count: u32) {
        self.enable_shadow_frame_inner(slot_count, true);
    }

    fn enable_shadow_frame_inner(&mut self, slot_count: u32, post_init: bool) {
        if crate::codegen::helpers::native_stack_roots_enabled() {
            self.shadow_frame_requested = true;
            self.shadow_frame_post_init_region = post_init;
            self.stack_map_requested = slot_count != 0;
            self.stack_map_slot_count = slot_count;
            return;
        }
        if self.shadow_frame_slot.is_some() {
            return;
        }
        // Record the request (and its region) even when no frame is emitted:
        // `reserve_shadow_slot` uses it to tell "nothing to root yet" from
        // "shadow stack disabled", and to place a lazily-created push line in
        // the same region `enable_*_shadow_frame` would have used.
        self.shadow_frame_requested = true;
        self.shadow_frame_post_init_region = post_init;
        if slot_count == 0 {
            return;
        }
        self.emit_shadow_frame_push(slot_count, post_init);
    }

    fn emit_shadow_frame_push(&mut self, slot_count: u32, post_init: bool) {
        use crate::types::{I64, PTR};
        let handle_slot = self.alloca_entry(I64);
        let state_slot = self.alloca_entry(PTR);
        // Null-initialize in `entry_allocas`, which is always spliced at the
        // very top of block 0 — so the slot is initialized even when the push
        // itself lives in `entry_post_init_setup` (spliced later, after the
        // runtime init prelude). An inline slot store that somehow ran before
        // the push would then read null and take its runtime-call arm rather
        // than an undef pointer. Where the push dominates, LLVM sees the later
        // store of a `nonnull` return and folds that arm away.
        self.entry_allocas
            .push(format!("  store ptr null, ptr {}", state_slot));
        let state_reg = format!("%r{}", self.reg_counter.next());
        let top_ptr_reg = format!("%r{}", self.reg_counter.next());
        let top_reg = format!("%r{}", self.reg_counter.next());
        let handle_reg = format!("%r{}", self.reg_counter.next());
        let push_line = shadow_frame_push_line(&state_reg, slot_count);
        let rest = shadow_frame_handle_lines(
            &state_reg,
            &state_slot,
            &handle_slot,
            &top_ptr_reg,
            &top_reg,
            &handle_reg,
        );
        // #11836: in the post-init region the push goes FIRST. That region
        // also holds the entry-hoisted `js_shadow_slot_bind` calls
        // (`entry_init_load_rooted_global`, `root_entry_alloca`), and a bind
        // binds into whatever frame is on top when it runs: before this
        // functions push that is the callers frame (or none), so the slot is
        // never rooted here and an evacuating minor leaves it naming
        // from-space. Insert platform shadow-frame setup before every bind.
        let (region, line_idx) = if post_init {
            (&mut self.entry_post_init_setup, 0)
        } else {
            let line_idx = self.entry_allocas.len();
            (&mut self.entry_allocas, line_idx)
        };
        let line_count = 1 + rest.len();
        region.splice(line_idx..line_idx, std::iter::once(push_line).chain(rest));
        self.shadow_frame_push = Some(ShadowFramePush {
            post_init,
            line_idx,
            line_count,
            handle_reg: state_reg,
        });
        self.shadow_frame_slot_count = slot_count;
        self.shadow_frame_slot = Some(handle_slot);
        self.shadow_state_slot = Some(state_slot);
    }

    /// The entry alloca holding this thread's `ShadowStackState` address, when
    /// this function pushed a shadow frame. `None` means the inline slot
    /// stores have no base to work from and callers must use the `extern "C"`
    /// entry points.
    pub fn shadow_state_slot(&self) -> Option<&str> {
        self.shadow_state_slot.as_deref()
    }

    /// Reserve one more GC-root slot in this function's shadow frame and
    /// return its index, rewriting the already-emitted
    /// `js_shadow_frame_push` count in place.
    ///
    /// `collect_pointer_typed_locals` sizes the frame before lowering, from
    /// the HIR locals it can see. Scalar replacement (#6968) creates storage
    /// that has no HIR local of its own — one entry-block alloca per object
    /// field / array element — so a heap value living in one of those is
    /// invisible to the pre-lowering count. Rather than teach the collector
    /// to predict every scalar-replacement decision (they are taken later, on
    /// conditions the collector does not evaluate), the frame grows on demand
    /// at the store site that actually needs the root.
    ///
    /// Returns `None` when shadow-stack emission is switched off for this
    /// build, in which case the caller must not emit slot traffic either.
    /// When the frame was skipped as empty, one is created here.
    pub fn reserve_shadow_slot(&mut self) -> Option<u32> {
        if !self.shadow_frame_requested {
            return None;
        }
        if crate::codegen::helpers::native_stack_roots_enabled() {
            let idx = self.stack_map_slot_count;
            self.stack_map_slot_count += 1;
            self.stack_map_requested = true;
            return Some(idx);
        }
        if self.shadow_frame_push.is_none() {
            let post_init = self.shadow_frame_post_init_region;
            self.emit_shadow_frame_push(0, post_init);
        }
        let idx = self.shadow_frame_slot_count;
        self.shadow_frame_slot_count += 1;
        let count = self.shadow_frame_slot_count;
        let Some(push) = &self.shadow_frame_push else {
            return None;
        };
        let (post_init, line_idx) = (push.post_init, push.line_idx);
        let line = shadow_frame_push_line(&push.handle_reg, count);
        let region = if post_init {
            &mut self.entry_post_init_setup
        } else {
            &mut self.entry_allocas
        };
        region[line_idx] = line;
        Some(idx)
    }

    /// Mark the current end of the entry block as the boundary between
    /// the init prelude (`js_gc_init`, `__perry_init_strings_*`) and
    /// user code. Hoisted post-init setup (cached global loads) is
    /// spliced in at this point so it dominates every use yet sees the
    /// initialized module state. Call this once, immediately after the
    /// codegen has emitted the init prelude into block 0 and before any
    /// user statement is lowered.
    pub fn mark_entry_init_boundary(&mut self) {
        if let Some(blk) = self.blocks.first() {
            self.entry_init_boundary = Some(blk.instruction_count());
        } else {
            self.entry_init_boundary = Some(0);
        }
    }

    pub fn add_pre_return_void_call(&mut self, func_name: impl Into<String>) {
        self.pre_return_void_calls.push(func_name.into());
    }

    pub(crate) fn add_pre_return_call_with(&mut self, func_name: &str, slot: String) {
        self.pre_return_calls_with.push((func_name.into(), slot));
    }

    /// Invoke-EH (#7302): enter/leave a handler scope. While a scope is
    /// active, every potentially-throwing call any block of this function
    /// emits carries an unwind edge to the scope's landing-pad label.
    pub fn push_eh_scope(&self, lpad_label: String) {
        self.reg_counter.push_eh_scope(lpad_label);
    }

    /// Enter an EH scope with its chaining information (`block::EhScope`).
    pub fn push_eh_scope_entry(&self, scope: crate::block::EhScope) {
        self.reg_counter.push_eh_scope_entry(scope);
    }

    pub(crate) fn enter_copied_frame(&self, symbol: &str) {
        self.reg_counter.enter_copied_frame(symbol);
    }

    pub(crate) fn leave_copied_frame(&self) {
        self.reg_counter.leave_copied_frame();
    }

    pub fn pop_eh_scope(&self) -> Option<crate::block::EhScope> {
        self.reg_counter.pop_eh_scope()
    }

    /// The innermost active EH scope of this function, if any.
    pub fn innermost_eh_scope(&self) -> Option<crate::block::EhScope> {
        self.reg_counter.innermost_eh_scope()
    }

    /// Number of active EH scopes (handlers and action scopes).
    pub fn eh_scope_depth(&self) -> usize {
        self.reg_counter.eh_scope_depth()
    }

    /// The function's one entry-block buffer of at least `count` doubles, for
    /// values staged immediately before the ONE runtime call that consumes
    /// them. Every such site shares it, so a body with hundreds of sites holds
    /// one buffer of the largest size, not one per site.
    ///
    /// `None` while another site holds it: a site acquires the buffer before
    /// lowering its first value, so a staging site nested in one of those
    /// values is refused and takes its unstaged path instead of overwriting
    /// the outer site's values. Release right after the consuming call.
    pub(crate) fn acquire_staging_values(&mut self, count: usize) -> Option<String> {
        if self.staging_values_held {
            return None;
        }
        self.staging_values_held = true;
        Some(match &mut self.staging_values {
            Some((reg, max)) => {
                *max = (*max).max(count);
                reg.clone()
            }
            None => {
                let reg = format!("%r{}", self.reg_counter.next());
                self.staging_values = Some((reg.clone(), count));
                reg
            }
        })
    }

    /// Give the staging buffer back once its consuming call is emitted.
    pub(crate) fn release_staging_values(&mut self) {
        self.staging_values_held = false;
    }

    /// Allocate a fresh stack slot in the function entry block. Returns
    /// the SSA pointer name (e.g. `%r42`). The instruction is emitted at
    /// the top of block 0, ahead of any existing entry-block code, so
    /// the slot dominates every reachable use — even from inside nested
    /// if/else branches that would otherwise produce a "does not dominate
    /// all uses" verifier error.
    pub fn alloca_entry(&mut self, ty: LlvmType) -> String {
        let r = format!("%r{}", self.reg_counter.next());
        self.entry_allocas.push(format!("  {} = alloca {}", r, ty));
        r
    }

    /// The current thread's address of the thread-local global `@global`,
    /// computed ONCE per function invocation at the top of the entry block
    /// (`llvm.threadlocal.address`) and returned as an SSA `ptr` register that
    /// every later access in the function reuses.
    ///
    /// Each textual use of a thread-local global is otherwise materialized
    /// per basic block by the backend: a `tlv_get_addr` call on Darwin for
    /// every load, and an `fs:`-based address recomputed every loop iteration
    /// on x86_64. One address per invocation makes a hit a plain load.
    ///
    /// It is correct because a perry function invocation runs start to finish
    /// on one thread: an agent never migrates a running frame, and every
    /// re-entry (another agent calling the same function, an async or
    /// generator step) is a new invocation that computes its own address. The
    /// address is not a heap value, so collections never move it.
    ///
    /// The caller declares `llvm.threadlocal.address.p0` in the module.
    pub fn entry_tls_address(&mut self, global: &str) -> String {
        if let Some((_, reg, _)) = self
            .entry_tls_addresses
            .iter()
            .find(|(g, _, _)| g == global)
        {
            return reg.clone();
        }
        let reg = format!("%r{}", self.reg_counter.next());
        self.entry_allocas.push(format!(
            "  {reg} = call ptr @{TLS_ADDRESS_INTRINSIC}(ptr @{global})"
        ));
        self.entry_tls_addresses
            .push((global.to_string(), reg.clone(), false));
        reg
    }

    /// Keep a runtime cursor's address in one register. Otherwise the x86
    /// backend folds every field load back into a long fs: displacement,
    /// duplicating TLS addressing at each operation. The tied empty asm emits
    /// no instruction; it only preserves the once-per-activation address.
    pub(crate) fn entry_materialized_tls_address(&mut self, global: &str) -> String {
        let address = self.entry_tls_address(global);
        let entry = self
            .entry_tls_addresses
            .iter_mut()
            .find(|(g, _, _)| g == global)
            .unwrap();
        if entry.2 {
            return address;
        }
        let held = format!("%r{}", self.reg_counter.next());
        self.entry_allocas.push(format!(
            "  {held} = call ptr asm \"\", \"=r,0\"(ptr {address}) \"gc-leaf-function\""
        ));
        entry.1 = held.clone();
        entry.2 = true;
        held
    }

    /// Allocate a fixed-size `[count x elem_ty]` array slot in the function
    /// entry block. Returned register is a `ptr` to the array; index it with
    /// `gep(elem_ty, reg, [(I64, i)])`.
    ///
    /// LLVM lowers a non-entry-block `alloca` as a runtime `sub %rsp, N`
    /// with no matching restore — every loop iteration through such a block
    /// permanently shrinks the stack. Issue #167 hit this for the args-array
    /// allocas in `js_native_call_method` dispatch sites: a tight
    /// `for (i = 0; i < N; i++) buf.readInt32BE(i*4)` ate ~16 bytes of stack
    /// per iteration and SIGSEGV'd around iteration 250k–300k. The cure is
    /// to hoist these allocas to the entry block (executed once at function
    /// prologue) — what this helper enforces.
    pub fn alloca_entry_array(&mut self, elem_ty: LlvmType, count: usize) -> String {
        let r = format!("%r{}", self.reg_counter.next());
        self.entry_allocas
            .push(format!("  {} = alloca [{} x {}]", r, count, elem_ty));
        r
    }

    /// FRAMECL S2: this function can hold a compiler-owned root record
    /// published as native statepoint homes (`alloca_entry_root_record`).
    pub(crate) fn root_records_admitted(&self) -> bool {
        self.shadow_frame_requested && crate::codegen::helpers::native_stack_roots_enabled()
    }

    /// A compiler-owned stack record is a range of ordinary GC words.
    /// Native emission publishes the range through the existing home map;
    /// the shadow backend binds its fields to the existing frame instead.
    pub(crate) fn alloca_entry_root_record(&mut self, count: usize) -> (String, Vec<String>) {
        let native = crate::codegen::helpers::native_stack_roots_enabled();
        let record = format!("%r{}", self.reg_counter.next());
        let elem = if native { "ptr addrspace(1)" } else { "double" };
        let metadata = if native {
            ", !perry.native.home !{}"
        } else {
            ""
        };
        self.entry_allocas.push(format!(
            "  {record} = alloca [{count} x {elem}], align 8{metadata}"
        ));
        let mut fields = Vec::new();
        for i in 0..count {
            let field = format!("%r{}", self.reg_counter.next());
            self.entry_allocas.push(format!(
                "  {field} = getelementptr double, ptr {record}, i64 {i}"
            ));
            self.entry_allocas
                .push(format!("  store double 0.0, ptr {field}"));
            let slot = self
                .reserve_shadow_slot()
                .expect("record needs a root frame");
            if !native {
                self.entry_setup_call_void(
                    "js_shadow_slot_bind",
                    &[
                        (crate::types::I32, &slot.to_string()),
                        (crate::types::PTR, &field),
                    ],
                );
            }
            fields.push(field);
        }
        (record, fields)
    }

    /// Allocate a byte buffer in the entry block with an explicit ABI
    /// alignment. Used for C-layout POD records where field GEPs must rest on
    /// a verifier-checked stack object, not JS object storage.
    pub fn alloca_entry_bytes_aligned(&mut self, size: u32, alignment: u32) -> String {
        let r = format!("%r{}", self.reg_counter.next());
        self.entry_allocas.push(format!(
            "  {} = alloca [{} x i8], align {}",
            r, size, alignment
        ));
        r
    }

    /// Push a store instruction into the entry-block alloca section.
    /// Used to initialize allocas to a safe default (e.g. TAG_UNDEFINED)
    /// at the top of the function, before any user code runs.
    pub fn entry_allocas_push_store(&mut self, ty: crate::types::LlvmType, val: &str, ptr: &str) {
        self.entry_allocas
            .push(format!("  store {} {}, ptr {}", ty, val, ptr));
    }

    /// Emit a one-time void call in the function-entry setup region.
    ///
    /// Use this for metadata/registration work that must happen before
    /// any reachable hot-path use but does not need to run at each use
    /// site. If the function has an init prelude boundary, the call is
    /// spliced after runtime/string initialization; otherwise it is
    /// emitted at the top of the entry block with the other entry setup.
    pub fn entry_setup_call_void(&mut self, func_name: &str, args: &[(LlvmType, &str)]) {
        crate::ext_registry::record_ffi_call(func_name);
        self.reg_counter
            .note_shadow_slot_write(func_name, args.get(1).map(|(_, v)| *v));
        let arg_str = args
            .iter()
            .map(|(ty, value)| format!("{} {}", ty, value))
            .collect::<Vec<_>>()
            .join(", ");
        let line = format!("  call void @{}({})", func_name, arg_str);
        self.entry_post_init_setup.push(line);
    }

    /// Preserve the NaN-box tag when placing an integer-ABI receiver in a DOUBLE root.
    pub(crate) fn entry_bitcast_i64_to_double(&mut self, bits: &str) -> String {
        let value = format!("%r{}", self.reg_counter.next());
        self.entry_allocas
            .push(format!("  {value} = bitcast i64 {bits} to double"));
        value
    }

    /// Bind a typed host entry receiver before its first bootstrap/runtime call.
    pub(crate) fn bind_entry_shadow_slot(&mut self, index: u32, slot: &str) {
        crate::ext_registry::record_ffi_call("js_shadow_slot_bind");
        self.reg_counter
            .note_shadow_slot_write("js_shadow_slot_bind", Some(slot));
        self.entry_allocas.push(format!(
            "  call void @js_shadow_slot_bind(i32 {index}, ptr {slot})"
        ));
    }

    /// Emit a one-time function-entry init sequence: allocate a `ptr`
    /// slot, call `func_name()` (no args), store the result in the
    /// slot, return the slot pointer name. Used by the inline bump
    /// allocator to cache the per-thread `InlineArenaState` pointer
    /// once per JS function (instead of paying a TLS access on every
    /// `new ClassName()`).
    ///
    /// Lives in `entry_allocas` so the call + store run before any
    /// user code in the entry block, dominating every reachable use.
    /// The slot pointer is returned for the caller to load from at
    /// each subsequent allocation site.
    /// An entry-block `ptr` slot initialized to `null`, for a value that is
    /// resolved lazily at its first use (see `load_inline_arena_state`).
    pub fn alloca_entry_null_ptr(&mut self) -> String {
        let slot = self.alloca_entry(crate::types::PTR);
        self.entry_allocas
            .push(format!("  store ptr null, ptr {}", slot));
        slot
    }

    /// An entry-block slot of `ty` initialized to `zeroinitializer`, so every
    /// reachable use, however lazily it allocated the slot, reads zero first.
    pub fn alloca_entry_zeroed(&mut self, ty: LlvmType) -> String {
        let slot = self.alloca_entry(ty);
        self.entry_allocas
            .push(format!("  store {} zeroinitializer, ptr {}", ty, slot));
        slot
    }

    pub fn entry_init_call_ptr(&mut self, func_name: &str) -> String {
        let slot = self.alloca_entry(crate::types::PTR);
        let result_reg = format!("%r{}", self.reg_counter.next());
        let call_line = format!("  {} = call ptr @{}()", result_reg, func_name);
        let store_line = format!("  store ptr {}, ptr {}", result_reg, slot);
        // Mirror `entry_init_load_global`: in a function with an init prelude
        // (main), the callee touches runtime state, so the call must run
        // AFTER `js_gc_init` — placing it with the allocas SIGSEGVs at
        // startup the moment a caller's site gets inlined into main.
        if self.entry_init_boundary.is_some() {
            self.entry_post_init_setup.push(call_line);
            self.entry_post_init_setup.push(store_line);
        } else {
            self.entry_allocas.push(call_line);
            self.entry_allocas.push(store_line);
        }
        slot
    }

    /// Compose the 16-byte object-header prefix the inline `new` path stores
    /// per allocation — `[GcHeader packed word | class_id | ShapeId << 32]` —
    /// ONCE per function, as a `<2 x i64>` SSA value, and return its register.
    ///
    /// # Why a vector, and why once per function (#8122)
    ///
    /// The header prefix is two adjacent 8-byte words. The second holds the ShapeId, a
    /// MODULE-INIT value loaded from a global, so the pair is not a constant: LLVM stores it
    /// as two scalars, rematerialises the 40-bit `gc_packed` immediate (`mov` + two `movk`)
    /// at every allocation and shifts/ors the second word per allocation (+4.5 instructions
    /// per `new` on `push_cls`/`churn_alloc`).
    ///
    /// Building the pair here, after the init prelude (the ShapeId global is
    /// populated by `__perry_init_strings_*`), yields one live `q` register
    /// (or one stack reload) and one `str q` per allocation.
    ///
    /// `shape_slot` is the i32 entry alloca returned by `entry_init_load_global`
    /// for the class's ShapeId global; the lines emitted here are appended to
    /// the SAME region, so they run after its load+store.
    pub fn entry_init_object_header_image(
        &mut self,
        shape_slot: &str,
        gc_packed: u64,
        class_id: u32,
    ) -> String {
        let shape_i32 = format!("%r{}", self.reg_counter.next());
        let shape_i64 = format!("%r{}", self.reg_counter.next());
        let shape_shifted = format!("%r{}", self.reg_counter.next());
        let header_word = format!("%r{}", self.reg_counter.next());
        let image = format!("%r{}", self.reg_counter.next());
        let lines = [
            format!("  {} = load i32, ptr {}", shape_i32, shape_slot),
            format!("  {} = zext i32 {} to i64", shape_i64, shape_i32),
            format!("  {} = shl i64 {}, 32", shape_shifted, shape_i64),
            format!("  {} = or i64 {}, {}", header_word, shape_shifted, class_id),
            format!(
                "  {} = insertelement <2 x i64> <i64 {}, i64 0>, i64 {}, i32 1",
                image, gc_packed, header_word
            ),
        ];
        let region = if self.entry_init_boundary.is_some() {
            &mut self.entry_post_init_setup
        } else {
            &mut self.entry_allocas
        };
        region.extend(lines);
        image
    }

    /// Emit a one-time function-entry load of a module global into a
    /// stack slot, returning the slot pointer. Used by the inline
    /// bump allocator to cache class-static values like the per-class
    /// `keys_array` global once per function instead of reloading it
    /// inside the hot allocation loop.
    ///
    /// LLVM's LICM should hoist a loop-invariant global load on its
    /// own, but doesn't when the loop body contains a call to an
    /// external function (like `js_inline_arena_slow_alloc`) that
    /// LLVM can't prove won't modify the global. Hoisting manually
    /// at the codegen layer sidesteps the alias-analysis question.
    pub fn entry_init_load_global(
        &mut self,
        global_name: &str,
        ty: crate::types::LlvmType,
    ) -> String {
        let slot = self.alloca_entry(ty);
        let result_reg = format!("%r{}", self.reg_counter.next());
        // The alloca dominates everything, but the load+store of the
        // global must run AFTER the entry-block init prelude (which is
        // what populates module-init globals like `@perry_class_keys_*`).
        // If a boundary has been marked, splice the load+store into
        // `entry_post_init_setup`; otherwise (no init prelude in this
        // function) we can put them right at the top with the alloca.
        let load_line = format!("  {} = load {}, ptr @{}", result_reg, ty, global_name);
        let store_line = format!("  store {} {}, ptr {}", ty, result_reg, slot);
        if self.entry_init_boundary.is_some() {
            self.entry_post_init_setup.push(load_line);
            self.entry_post_init_setup.push(store_line);
        } else {
            self.entry_allocas.push(load_line);
            self.entry_allocas.push(store_line);
        }
        slot
    }

    /// Create a new basic block with the given semantic name (e.g. "entry",
    /// "if.then"). A numeric suffix is appended to make the label unique
    /// across the function.
    pub fn create_block(&mut self, name: &str) -> &mut LlBlock {
        assert!(
            self.spooled_body.is_none(),
            "cannot resume a sealed function body"
        );
        let label = format!("{}.{}", name, self.block_counter);
        self.block_counter += 1;
        let block = LlBlock::new_with_fp_flags(label, self.reg_counter.clone(), self.fp_flags);
        self.blocks.push(block);
        // Safe unwrap: we just pushed.
        self.blocks.last_mut().unwrap()
    }

    /// [`Self::create_block`] for a slow arm the emitter creates itself (a
    /// guard miss, a generic fallback, a cold path): branches into it are
    /// weighted unlikely (`LlBlock::cond_br`).
    pub fn create_cold_block(&mut self, name: &str) -> &mut LlBlock {
        let block = self.create_block(name);
        block.mark_cold_arm();
        block
    }

    /// Accessor for an earlier block by index — needed when codegen has to
    /// come back and append to a predecessor (e.g. patching an unreachable
    /// fallthrough).
    pub fn block_mut(&mut self, idx: usize) -> Option<&mut LlBlock> {
        assert!(
            self.spooled_body.is_none(),
            "cannot resume a sealed function body"
        );
        self.blocks.get_mut(idx)
    }

    pub fn blocks(&self) -> &[LlBlock] {
        &self.blocks
    }

    /// Release builder caches and spare instruction capacity after emission.
    /// This preserves every instruction and all root/function metadata needed
    /// by later whole-function passes. Call after the body's final emission,
    /// including wrappers/helpers; repeated calls are harmless.
    pub(crate) fn reclaim_emission_storage(&mut self) {
        for block in &mut self.blocks {
            block.reclaim_emission_storage();
        }
        self.blocks.shrink_to_fit();
    }

    /// Mutable block list, for the whole-function passes that run after
    /// lowering. See [`crate::root_reload`].
    pub(crate) fn blocks_mut(&mut self) -> &mut Vec<LlBlock> {
        assert!(
            self.spooled_body.is_none(),
            "cannot resume a sealed function body"
        );
        &mut self.blocks
    }

    pub(crate) fn reg_counter(&self) -> &RegCounter {
        &self.reg_counter
    }

    pub(crate) fn reg_counter_rc(&self) -> Rc<RegCounter> {
        self.reg_counter.clone()
    }

    /// Index in block 0 where `entry_post_init_setup` is spliced, if this
    /// function has an init prelude. See [`note_entry_block_insertions`].
    ///
    /// [`note_entry_block_insertions`]: LlFunction::note_entry_block_insertions
    pub(crate) fn entry_init_boundary(&self) -> Option<usize> {
        self.entry_init_boundary
    }

    /// Tell the function that `n` instructions were inserted into block 0 **at
    /// or above** the splice point, so the splice still lands in the same place
    /// relative to the prelude.
    ///
    /// ★ The count must be exactly the insertions at index ≤ the boundary.
    /// Neither error is cosmetic:
    ///
    /// - **under-counting** leaves the splice too early, and the tail of the
    ///   init prelude ends up below it — a `keys_array` global read hoisted
    ///   above the `__perry_init_strings_*` call that populates it, i.e. a
    ///   zero, silently;
    /// - **over-counting** — bumping by every insertion, including the ones
    ///   below the boundary — leaves the splice too LATE, and `to_ir` clamps an
    ///   out-of-range boundary with `.min(instruction_count())`, which moves the
    ///   whole post-init region to the END of the entry block. For a function
    ///   built by `enable_post_init_shadow_frame` that region contains the
    ///   `js_shadow_frame_enter` call itself, so every `js_shadow_slot_bind`
    ///   in the body then runs with no frame pushed and roots NOTHING. Measured:
    ///   the allocation-point acceptance arm went 30/30 → 0/30 with
    ///   `TypeError: value is not a function`, which reads exactly like the
    ///   rooting bug the pass was written to fix.
    pub(crate) fn note_entry_block_insertions(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        if let Some(b) = self.entry_init_boundary.as_mut() {
            *b += n;
        }
    }

    pub fn num_blocks(&self) -> usize {
        self.blocks.len()
    }

    /// #8175: install the module's `preserve_nonecc` symbol registry on this
    /// function's counter, so its call sites stamp the call-site convention
    /// and its own define/declare rendering can consult the same set. Called
    /// by `LlModule::define_function` for every function.
    pub(crate) fn set_preserve_none_fns(&self, fns: Rc<RefCell<HashSet<String>>>) {
        self.reg_counter.set_preserve_none_fns(fns);
    }

    /// Install the compilation's call-effect table (`CompileOptions::
    /// gc_effects`) on this function's counter.
    pub(crate) fn set_gc_effects(&self, effects: Arc<crate::gc_call_effects::GcEffects>) {
        self.reg_counter.set_gc_effects(effects);
    }

    /// The compilation's call-effect table this function is lowered under.
    pub(crate) fn gc_effects(&self) -> Arc<crate::gc_call_effects::GcEffects> {
        self.reg_counter.gc_effects()
    }

    /// A new function of the same module, registries shared, for a body a
    /// lowering context emits outside the function it is lowering.
    pub(crate) fn sibling(&self, name: impl Into<String>, return_type: LlvmType) -> LlFunction {
        let f = Self::new_with_fp_flags(name, return_type, Vec::new(), self.fp_flags);
        f.reg_counter.share_module_state(&self.reg_counter);
        f
    }

    /// Install the module's `JsFunctionInfo` state (`crate::fn_info`).
    pub(crate) fn set_fn_infos(&self, infos: Rc<RefCell<crate::fn_info::FnInfoState>>) {
        self.reg_counter.set_fn_infos(infos);
    }

    /// Point this function's null-guard loads at the module's (possibly
    /// module-prefixed) null-guard global. See `RegCounter::null_guard_symbol`.
    pub(crate) fn set_null_guard_global(&self, global: &str) {
        self.reg_counter.set_null_guard_global(global);
    }

    /// See `RegCounter::set_thread_guards`.
    pub(crate) fn set_thread_guards(
        &self,
        guards: Option<crate::codegen::thread_guard::ThreadGuards>,
    ) {
        self.reg_counter.set_thread_guards(guards);
    }

    /// Whether this function's define header (and every declare of it) must
    /// carry the `preserve_nonecc` calling convention (#8175). Render-time
    /// lookup against the module registry, so define order never matters.
    pub(crate) fn is_preserve_none(&self) -> bool {
        self.reg_counter.callee_preserve_none(&self.name)
    }

    /// Whether final rendering must lower shadow-slot bindings into native
    /// `addrspace(1)` roots before RS4GC runs.
    ///
    /// The direct C-API backend normally consumes [`FinalItem`]s before
    /// [`Self::to_ir`] applies this whole-function lowering. Its callers use
    /// this bit to select the finalized text stream for mapped functions;
    /// otherwise the native module keeps `js_shadow_slot_bind` calls while
    /// claiming `gc "statepoint-example"`, and the collector gets no roots.
    pub(crate) fn stack_map_requested(&self) -> bool {
        self.stack_map_requested
    }

    /// Label of the last-created block — convenience for expression codegen
    /// that needs to feed a phi node the predecessor label after compiling a
    /// sub-expression whose control flow may have split.
    pub fn last_block_label(&self) -> Option<&str> {
        self.blocks.last().map(|b| b.label.as_str())
    }

    /// Cheap estimate of this function's rendered IR size in bytes, used to
    /// balance codegen-unit partitioning (#5391) without rendering twice. Sums
    /// the byte length of every instruction + entry alloca (the dominant terms);
    /// block labels/headers are a small fixed overhead per block.
    pub fn estimated_ir_bytes(&self) -> usize {
        if let Some(body) = &self.spooled_body {
            let sealed_bytes = if self.spool_finalizing.get() {
                body.final_bytes
            } else {
                body.lowering_bytes
            };
            return sealed_bytes - body.sealed_name_len + self.name.len();
        }
        let body: usize = self
            .blocks
            .iter()
            .map(|b| b.insts().iter().map(|i| i.text_len() + 1).sum::<usize>() + b.label.len() + 4)
            .sum();
        let allocas: usize = self.entry_allocas.iter().map(|a| a.len() + 1).sum();
        body + allocas + self.name.len() + 64 + usize::from(self.staging_values.is_some()) * 48
    }

    /// [`Self::estimated_ir_bytes`] without the blocks that end in
    /// `unreachable` (a throw's arm, which inlining copies but never runs on
    /// the hot path). The R-INLINE-FRAMES admission of a body that may throw
    /// counts these bytes against the guarded-specialization budget.
    pub fn estimated_hot_ir_bytes(&self) -> usize {
        if self.spooled_body.is_some() {
            return self.estimated_ir_bytes();
        }
        let cold: usize = self
            .blocks
            .iter()
            .filter(|b| {
                b.insts().last().is_some_and(|i| {
                    let mut text = String::new();
                    i.render_into(&mut text);
                    text.trim_start().starts_with("unreachable")
                })
            })
            .map(|b| b.insts().iter().map(|i| i.text_len() + 1).sum::<usize>() + b.label.len() + 4)
            .sum();
        self.estimated_ir_bytes().saturating_sub(cold)
    }

    /// The `define ... {` line, and the ONLY place it is rendered.
    ///
    /// **#7982.** The in-process native path shares this renderer; a second copy drifts and
    /// silently lacks attributes such as `"frame-pointer"="non-leaf"` and
    /// `gc "statepoint-example"`. Missing the GC strategy means RS4GC never runs on a
    /// natively-constructed module: it verifies, links and executes correctly on any program
    /// that does not collect, while having **no precise roots at all**. Nothing observable
    /// distinguishes that from a correct build until a collection frees something live
    /// (#7332's shape).
    ///
    /// `force_external` is the codegen-unit case: unit splitting promotes
    /// internal/private definitions so cross-unit calls bind (mirror of
    /// `render_fn_external`).
    pub fn define_header(&self, force_external: bool) -> String {
        let attrs = crate::linker::application_size_function_attrs();
        let attrs = if (self.has_indexed_owner_region || self.private_resume_entry)
            && attrs == " optsize"
        {
            ""
        } else {
            attrs
        };
        self.define_header_with_size_attrs(force_external, attrs)
    }

    /// The linkage word a codegen-unit definition carries, empty when the
    /// definition is promoted to plain external.
    pub(crate) fn split_unit_linkage(linkage: &str) -> String {
        match linkage {
            "linkonce_odr" => "weak_odr ".to_string(),
            _ => String::new(),
        }
    }

    fn define_header_with_size_attrs(&self, force_external: bool, size_attrs: &str) -> String {
        let param_str = self
            .params
            .iter()
            .map(|(t, n)| format!("{} {}", t, n))
            .collect::<Vec<_>>()
            .join(", ");

        let linkage = if self.linkage.is_empty() {
            String::new()
        } else if force_external {
            // Unit splitting promotes local definitions, but a shared helper
            // (`linkonce_odr`: the birth routines, the index normalizer) is
            // emitted by every module that uses it and must keep folding at
            // link time. Mach-O has no ELF-style COMDAT fallback: a strong
            // copy per module is a duplicate symbol. `weak_odr` folds and,
            // unlike `linkonce_odr`, is not dropped from a unit that only
            // defines it for another unit's calls.
            Self::split_unit_linkage(&self.linkage)
        } else {
            format!("{} ", self.linkage)
        };

        // #8175: the calling convention survives `force_external` on purpose —
        // codegen-unit promotion changes VISIBILITY, never the ABI. A unit
        // that calls a promoted `preserve_nonecc` clone still calls it with
        // the clone's convention (declare + call site both carry the token),
        // so splitting is carried, not refused.
        let cconv: String = if self.is_preserve_none() {
            format!("{} ", crate::inst::PRESERVE_NONE_CC)
        } else if let Some(cc) = crate::expr::inline_birth::calling_convention(&self.name) {
            format!("{cc} ")
        } else {
            String::new()
        };

        let rs4gc = crate::codegen::helpers::rs4gc_enabled();
        // The HIR heuristic counts top-level statements, not the operations
        // inside a minified return/sequence expression. One such "small"
        // function can lower to megabytes of IR. Unconditional inlining then
        // duplicates the entire body into its callable wrapper and direct call
        // sites, overriding even LLVM's -Os/-Oz cost model. Keep genuinely
        // small helpers eligible; let LLVM decide for larger generated bodies.
        // The separate pre-statepoint admission already has its own budget.
        let force_inline = self.force_inline && self.estimated_ir_bytes() <= 8 * 1024;
        // Even a bounded small body can grow many cold callers when forced
        // into them. Under -Oz, let LLVM's minsize cost model choose ordinary
        // shadow-root inlines. This is not `noinline`: profitable inlines are
        // still allowed. Keep explicitly admitted pre-statepoint inlines and
        // native-root hints unchanged; their early-pass contract is separate.
        let minsize = size_attrs
            .split_ascii_whitespace()
            .any(|attr| attr == "minsize");
        let attrs = if self.pre_statepoint_inline || (force_inline && !rs4gc && !minsize) {
            " alwaysinline"
        } else if self.no_inline {
            " noinline"
        } else if self.inline_hint || (force_inline && rs4gc) {
            " inlinehint"
        } else {
            ""
        };
        // The native-stack walker recovers frames through the x29 chain, so
        // every generated function must link one; without the attribute,
        // textual-IR input gets no frame-pointer default from the clang
        // driver and LLVM may omit the chain even while saving x29.
        let frame_pointer = if crate::codegen::helpers::native_stack_roots_enabled() {
            " \"frame-pointer\"=\"non-leaf\""
        } else {
            ""
        };
        // Try/catch does not lower to setjmp/longjmp (#7302), so nothing can jump past a
        // `gc.relocate` and statepoints cover every function.
        // Unsupported platforms have no statepoint strategy; supported
        // native targets use it for every rooted function.
        let gc_strategy =
            if self.stack_map_requested && crate::codegen::helpers::native_stack_roots_enabled() {
                " gc \"statepoint-example\""
            } else {
                ""
            };
        // Invoke-EH (#7302): functions containing landing/funclet pads name
        // their personality on the define line. LLVM's grammar orders these
        // `[fn attrs] [gc] [personality]`, so the strategy precedes it.
        let personality = match self.personality {
            Some(p) => format!(" personality ptr @{}", p),
            None => String::new(),
        };
        // CALLLOC1: a `--debug-symbols` build reads an `Error`'s source line
        // from the innermost JS frame's return address, so no JS frame may
        // leave the stack by a sibling call before the callee throws (a
        // getter whose last act is a throwing read would vanish, and the
        // caller's line would print instead).
        let tail_calls = if self.disable_tail_calls || crate::codegen::helpers::debug_frames_kept()
        {
            " \"disable-tail-calls\"=\"true\""
        } else if program_proper_tail_calls() {
            " \"perry-proper-tail-calls\""
        } else {
            ""
        };
        let nanbox_operands = match (
            self.nanbox_operands,
            self.inline_pays && self.pre_statepoint_inline,
        ) {
            (true, true) => " \"perry-nanbox-operands\" \"perry-inline-pays\"",
            (true, false) => " \"perry-nanbox-operands\"",
            (false, true) => " \"perry-inline-pays\"",
            (false, false) => "",
        };
        let startup = match (self.startup, self.continuation) {
            (true, true) => " \"perry-startup\" \"perry-continuation\"",
            (true, false) => " \"perry-startup\"",
            (false, true) => " \"perry-continuation\"",
            (false, false) => "",
        };
        let js_frame = if self.js_frame {
            format!(" \"{JS_FRAME_ATTR}\"")
        } else {
            String::new()
        };
        // On x86_64 Linux every named JS body lives in the JS text section
        // (`helpers::js_text_section`): the `Error` capture tells a JS frame
        // from a runtime one by that range. LLVM's grammar puts the
        // section after the fn attributes and before the GC strategy.
        let section = match crate::codegen::helpers::js_text_section() {
            Some(s) if self.js_text => format!(" section \"{s}\""),
            _ => String::new(),
        };
        format!(
            "define {}{}{} @{}({}){}{}{}{}{}{}{}{}{}{} {{",
            linkage,
            cconv,
            self.return_type,
            self.name,
            param_str,
            attrs,
            size_attrs,
            frame_pointer,
            tail_calls,
            nanbox_operands,
            startup,
            js_frame,
            section,
            gc_strategy,
            personality
        )
    }

    pub fn to_ir(&self) -> String {
        self.to_ir_with_gc_leaf_callees(&HashSet::new())
    }

    /// The frame-handle slot of a shadow frame that is actually rendered.
    ///
    /// The frame is sized before lowering, from bindings that may turn out
    /// never to be rooted (a specialized entry's `i32` parameter, a local the
    /// Number proof clears). A frame no slot write reaches holds only zeroes
    /// and roots nothing, so it is not rendered: no push, no pop, no pad
    /// restore. Decided here, after lowering, from the writes themselves.
    fn rendered_shadow_frame_slot(&self) -> Option<&String> {
        self.shadow_frame_slot
            .as_ref()
            .filter(|_| self.reg_counter.shadow_slot_written())
    }

    /// Whether line `idx` of the entry region (`post_init` selects which) is
    /// part of a shadow-frame push that is not rendered.
    fn is_unrendered_push_line(&self, post_init: bool, idx: usize) -> bool {
        match &self.shadow_frame_push {
            Some(push) if push.post_init == post_init => {
                self.rendered_shadow_frame_slot().is_none()
                    && (push.line_idx..push.line_idx + push.line_count).contains(&idx)
            }
            _ => false,
        }
    }

    /// Render with the module's transitive Perry-GC leaf closure available at
    /// direct call sites. Standalone function tests use [`Self::to_ir`] and an
    /// empty set; module and codegen-unit renderers compute the whole-module
    /// fixed point before serializing any function.
    pub(crate) fn to_ir_with_gc_leaf_callees(&self, gc_leaf_callees: &HashSet<String>) -> String {
        self.text_finish(gc_leaf_callees)
            .apply(self.render_unfinished(), gc_leaf_callees)
    }

    /// The function's text as its builder holds it: the define header, every
    /// finalized body line, and the closing brace — before the whole-function
    /// text passes [`TextFinish`] applies.
    pub(crate) fn render_unfinished(&self) -> String {
        let mut ir = self.define_header(false);
        ir.push('\n');
        self.for_each_final_line::<std::convert::Infallible>(&mut |line| {
            ir.push_str(line);
            ir.push('\n');
            Ok(())
        })
        .unwrap_or_else(|e| match e {});
        ir.push_str("}\n");

        // The return-site rewrite hooks (shadow-stack pop, entry diagnostics)
        // live in `for_each_final_item`, which the loop above already streamed
        // through. Re-applying them here would emit `%shadow_pop_l_0` twice in the same
        // function, which clang rejects for every module with a shadow frame.
        ir
    }

    /// Which whole-function text passes finish this function's rendering.
    /// Every decision that reads compile state (the root backend, which is
    /// per-thread) is made here, on the thread that owns the function; the
    /// returned plan applies on any thread.
    /// Whether this body's roots lower to native stack maps at text finish
    /// (`lower_precise_roots_to_native_stack`), which removes its shadow-slot
    /// bookkeeping calls.
    pub(crate) fn precise_roots_lowered(&self) -> bool {
        self.stack_map_requested
    }

    /// Whether this body's `js_shadow_slot_bind` / `js_shadow_slot_set` calls
    /// are dropped when its text is finished (`lower_roots_for_rs4gc` removes
    /// every one), so no analysis of the body may count them as calls.
    /// `PERRY_UNBOXED_CLASS_FIELDS=0` keeps counting them.
    pub(crate) fn shadow_slot_calls_vanish(&self) -> bool {
        self.precise_roots_lowered() && !crate::stmt::this_field_fast_off()
    }

    pub(crate) fn text_finish(&self, gc_leaf_callees: &HashSet<String>) -> TextFinish {
        TextFinish {
            name: self.name.clone(),
            precise_roots: self
                .stack_map_requested
                .then_some(self.stack_map_slot_count),
            annotate_leaf_calls: self.stack_map_requested && !gc_leaf_callees.is_empty(),
            // Conditioned on exactly the predicate `define_header` uses for
            // the GC strategy (#7982).
            retype_landing_pads: self.stack_map_requested
                && crate::codegen::helpers::native_stack_roots_enabled()
                && crate::codegen::helpers::rs4gc_enabled(),
            rewrite_eh_phis: self.personality.is_some(),
            gc_effects: self.gc_effects(),
        }
    }

    /// Stream every finalized BODY line of this function (block labels,
    /// entry-alloca and post-init splices, instructions, return-site
    /// rewrites; blank separator lines between blocks) in exactly the order
    /// [`to_ir`] renders them — `to_ir` IS this visitor plus the define
    /// header, closing brace, and the invoke-EH phi-predecessor rewrite
    /// (which needs whole-function analysis and therefore text; native
    /// construction bails on personality-carrying functions and takes the
    /// textual path — see codegen/mod.rs).
    ///
    /// This is the seam the native backend consumes: per finalized line,
    /// no per-function text materialization.
    pub fn for_each_final_line<E>(
        &self,
        sink: &mut dyn FnMut(&str) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut buf = String::new();
        self.for_each_final_item::<E>(&mut |item| {
            buf.clear();
            match item {
                FinalItem::Label(l) => {
                    buf.push_str(l);
                    buf.push(':');
                }
                FinalItem::Blank => {}
                FinalItem::Text(t) => buf.push_str(t),
                FinalItem::Inst(i) => i.render_into(&mut buf),
            }
            sink(&buf)
        })
    }

    /// Item-granular twin of [`for_each_final_line`], and the seam the native
    /// backend consumes: typed instructions arrive as [`FinalItem::Inst`] and
    /// are constructed directly, with no per-line text; only labels, entry
    /// splices, synthesized return-site rewrites, and `Raw` payload splits
    /// arrive as text. The two visitors cannot drift: the line visitor is a
    /// rendering adapter over this one.
    pub fn for_each_final_item<E>(
        &self,
        sink: &mut dyn FnMut(FinalItem<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        if let Some(body) = &self.spooled_body {
            let slice = if self.spool_finalizing.get() {
                &body.repaired
            } else {
                &body.original
            };
            let text = slice.read_for_visitor();
            for line in text.lines() {
                sink(FinalItem::Text(line))?;
            }
            return Ok(());
        }
        let rewrite_rets = self.rendered_shadow_frame_slot().is_some()
            || !self.pre_return_void_calls.is_empty()
            || !self.pre_return_calls_with.is_empty();
        let mut seq: u32 = 0;
        for (i, blk) in self.blocks.iter().enumerate() {
            if i > 0 {
                sink(FinalItem::Blank)?;
            }
            sink(FinalItem::Label(&blk.label))?;
            let is_entry = i == 0;
            if is_entry {
                if let Some((reg, count)) = &self.staging_values {
                    let alloca = format!("  {reg} = alloca [{count} x double], align 8");
                    self.text_item(&alloca, rewrite_rets, &mut seq, sink)?;
                }
                for (line_idx, alloca) in self.entry_allocas.iter().enumerate() {
                    if self.is_unrendered_push_line(false, line_idx) {
                        continue;
                    }
                    self.text_item(alloca, rewrite_rets, &mut seq, sink)?;
                }
            }
            let boundary = if is_entry {
                self.entry_init_boundary
                    .unwrap_or(0)
                    .min(blk.instruction_count())
            } else {
                usize::MAX
            };
            let mut idx = 0usize;
            let mut in_entry_block = is_entry;
            for inst in blk.insts() {
                if idx == boundary {
                    for (line_idx, line) in self.entry_post_init_setup.iter().enumerate() {
                        if self.is_unrendered_push_line(true, line_idx) {
                            continue;
                        }
                        self.text_item(line, rewrite_rets, &mut seq, sink)?;
                    }
                }
                entry_allocas::refuse_alloca_outside_entry_block(
                    &self.name,
                    &blk.label,
                    inst,
                    &mut in_entry_block,
                );
                self.inst_item(inst, rewrite_rets, &mut seq, sink)?;
                idx += 1;
            }
            if is_entry && idx == boundary {
                for (line_idx, line) in self.entry_post_init_setup.iter().enumerate() {
                    if self.is_unrendered_push_line(true, line_idx) {
                        continue;
                    }
                    self.text_item(line, rewrite_rets, &mut seq, sink)?;
                }
            }
        }
        Ok(())
    }

    fn inst_item<E>(
        &self,
        inst: &crate::inst::LlInst,
        rewrite_rets: bool,
        seq: &mut u32,
        sink: &mut dyn FnMut(FinalItem<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        use crate::inst::LlInst;
        // Multi-line raw payloads split exactly like text rendering followed
        // by the line-based rewrite pass would.
        if let LlInst::Raw(s) = inst {
            if s.contains('\n') {
                for l in s.split('\n') {
                    self.text_item(l, rewrite_rets, seq, sink)?;
                }
                return Ok(());
            }
        }
        if rewrite_rets {
            let is_rewritable_ret = match inst {
                LlInst::Ret { ty, .. } => *ty != "ptr",
                LlInst::RetVoid => true,
                LlInst::Raw(s) => {
                    let t = s.trim_start();
                    (t.starts_with("ret ") || t == "ret void") && !t.starts_with("ret ptr ")
                }
                _ => false,
            };
            if is_rewritable_ret {
                self.yield_ret_prologue(seq, sink)?;
            }
        }
        sink(FinalItem::Inst(inst))?;
        self.yield_pad_shadow_restore(inst, seq, sink)
    }

    /// Shadow-stack targets: a landing pad of a function that pushed a shadow
    /// frame makes that frame the top frame again, right after the pad's
    /// `js_eh_pad_enter` (which restores every managed stack whose entries
    /// carry frame marks). The frame handle lives in this frame, like the one
    /// every `ret` pops with; the frame may be created after the pad was
    /// emitted (`reserve_shadow_slot`), which is why this is a final rewrite.
    fn yield_pad_shadow_restore<E>(
        &self,
        inst: &crate::inst::LlInst,
        seq: &mut u32,
        sink: &mut dyn FnMut(FinalItem<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        let Some(handle_slot) = self.rendered_shadow_frame_slot() else {
            return Ok(());
        };
        if !matches!(inst, crate::inst::LlInst::Call { callee, .. } if callee == "js_eh_pad_enter")
        {
            return Ok(());
        }
        let load_reg = format!("%shadow_restore_l_{}", seq);
        *seq += 1;
        sink(FinalItem::Text(&format!(
            "  {} = load i64, ptr {}",
            load_reg, handle_slot
        )))?;
        sink(FinalItem::Text(&format!(
            "  call void @js_shadow_frame_restore_to(i64 {})",
            load_reg
        )))
    }

    /// Return-site rewrite, streamed: before every `ret` (except `ret ptr`),
    /// inject the pre-return void calls and the shadow-frame pop. Byte-equal
    /// to the old whole-text line scan.
    fn text_item<E>(
        &self,
        line: &str,
        rewrite_rets: bool,
        seq: &mut u32,
        sink: &mut dyn FnMut(FinalItem<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        if rewrite_rets {
            let trimmed = line.trim_start();
            if (trimmed.starts_with("ret ") || trimmed == "ret void")
                && !trimmed.starts_with("ret ptr ")
            {
                self.yield_ret_prologue(seq, sink)?;
            }
        }
        sink(FinalItem::Text(line))
    }

    fn yield_ret_prologue<E>(
        &self,
        seq: &mut u32,
        sink: &mut dyn FnMut(FinalItem<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        for func_name in &self.pre_return_void_calls {
            sink(FinalItem::Text(&format!("  call void @{}()", func_name)))?;
        }
        for (func_name, slot) in &self.pre_return_calls_with {
            let load_reg = format!("%pre_return_l_{seq}");
            *seq += 1;
            sink(FinalItem::Text(&format!(
                "  {load_reg} = load i32, ptr {slot}"
            )))?;
            sink(FinalItem::Text(&format!(
                "  call void @{func_name}(i32 {load_reg})"
            )))?;
        }
        if let Some(handle_slot) = self.rendered_shadow_frame_slot() {
            let load_reg = format!("%shadow_pop_l_{}", seq);
            *seq += 1;
            sink(FinalItem::Text(&format!(
                "  {} = load i64, ptr {}",
                load_reg, handle_slot
            )))?;
            sink(FinalItem::Text(&format!(
                "  call void @js_shadow_frame_pop(i64 {})",
                load_reg
            )))?;
        }
        Ok(())
    }
}

/// One finalized item of a function body. See
/// [`LlFunction::for_each_final_item`].
pub enum FinalItem<'a> {
    /// Block label (no trailing colon).
    Label(&'a str),
    /// Blank separator line between blocks.
    Blank,
    /// A pre-rendered text line (entry splices, return-site rewrites,
    /// multi-line raw payload splits).
    Text(&'a str),
    /// A typed instruction — the native backend constructs it directly.
    Inst(&'a crate::inst::LlInst),
}

#[cfg(test)]
mod emission_storage_tests;

#[cfg(test)]
mod define_header_tests {
    use super::*;

    fn probe() -> LlFunction {
        LlFunction::new(
            "perry_fn_probe",
            crate::types::DOUBLE,
            vec![(crate::types::DOUBLE, "%a".to_string())],
        )
    }

    /// `to_ir`'s first line and `define_header(false)` are the same string —
    /// asserted, not assumed, because they were two independent renderers
    /// until #7982 and the copy silently lost `gc "statepoint-example"`.
    /// A natively-constructed module without that strategy gets no RS4GC pass
    /// and therefore no precise roots, and it looks entirely correct until a
    /// collection frees something live.
    /// x86_64 Linux places a named JS body in the JS text section, the
    /// range the runtime's `Error` capture keeps frames of; a body without a
    /// published name, and every body on other targets, names no section.
    /// The native reader takes the clause off the define line and keeps the
    /// attributes it follows.
    #[test]
    fn a_named_js_body_lives_in_the_js_text_section_on_x86_64_linux() {
        let cases = [
            ("x86_64-unknown-linux-gnu", true, true),
            ("x86_64-unknown-linux-gnu", false, false),
            ("aarch64-unknown-linux-gnu", true, false),
            ("arm64-apple-macosx15.0.0", true, false),
            ("x86_64-pc-windows-msvc", true, false),
        ];
        for (triple, named, placed) in cases {
            crate::codegen::helpers::set_js_text_section_for_target(triple);
            let mut f = probe();
            f.js_text = named;
            let header = f.define_header(false);
            assert_eq!(
                header.contains("section \"perry_js_text\""),
                placed,
                "{triple} named={named}: {header}"
            );
            let parsed = crate::dialect::parse_header_for_tests(&header).expect("parses");
            assert_eq!(
                parsed.0.as_deref(),
                placed.then_some("perry_js_text"),
                "{header}"
            );
            assert!(!parsed.1.contains("section"), "{}", parsed.1);
        }
        crate::codegen::helpers::set_js_text_section_for_target("arm64-apple-macosx15.0.0");
    }

    #[test]
    fn to_ir_opens_with_exactly_the_shared_define_header() {
        for force_inline in [false, true] {
            for personality in [None, Some("perry_eh_personality")] {
                let mut f = probe();
                f.force_inline = force_inline;
                f.personality = personality;
                let ir = f.to_ir();
                let first = ir.lines().next().expect("to_ir emits a header line");
                assert_eq!(
                    first,
                    f.define_header(false),
                    "to_ir's header and define_header must be one renderer \
                     (force_inline={force_inline}, personality={personality:?})"
                );
            }
        }
    }

    #[test]
    fn pre_statepoint_inline_has_an_explicit_native_roots_budget() {
        use crate::codegen::helpers::NativeRootsPin;

        {
            let _shadow = NativeRootsPin::shadow();
            let mut ordinary = probe();
            ordinary.force_inline = true;
            assert!(ordinary.define_header(false).contains(" alwaysinline"));
        }

        {
            let _native = NativeRootsPin::native();
            let mut ordinary = probe();
            ordinary.force_inline = true;
            let ordinary_header = ordinary.define_header(false);
            assert!(ordinary_header.contains(" inlinehint"));
            assert!(
                !ordinary_header.contains(" alwaysinline"),
                "the early pass must not activate every historical force-inline hint: \
                 {ordinary_header}"
            );

            let mut admitted = probe();
            admitted.pre_statepoint_inline = true;
            let admitted_header = admitted.define_header(false);
            assert!(admitted_header.contains(" alwaysinline"));
            assert!(
                !admitted_header.contains(" inlinehint"),
                "an explicitly admitted function needs an unconditional attribute: \
                 {admitted_header}"
            );
        }
    }

    #[test]
    fn force_inline_is_bounded_by_generated_body_not_hir_statement_count() {
        use crate::codegen::helpers::NativeRootsPin;
        for native in [false, true] {
            let _pin = if native {
                NativeRootsPin::native()
            } else {
                NativeRootsPin::shadow()
            };
            let mut function = probe();
            function.force_inline = true;
            let entry = function.create_block("entry");
            for index in 0..512 {
                entry.emit_raw(format!("%large{index} = call double @expensive(double %a)"));
            }
            entry.ret(crate::types::DOUBLE, "%a");
            assert!(function.estimated_ir_bytes() > 8 * 1024);
            let header = function.define_header(false);
            assert!(!header.contains("alwaysinline"), "{header}");
            assert!(!header.contains("inlinehint"), "{header}");
            function.no_inline = true;
            assert!(function.define_header(false).contains("noinline"));
        }
    }

    #[test]
    fn minsize_defers_ordinary_shadow_inlining_to_llvm_for_both_renderers() {
        let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
        let mut function = probe();
        function.force_inline = true;
        function.linkage = "internal".to_string();
        assert!(function.estimated_ir_bytes() <= 8 * 1024);

        for external in [false, true] {
            for size_attrs in ["", " optsize", " optsize minsize"] {
                let header = function.define_header_with_size_attrs(external, size_attrs);
                assert_eq!(header.contains("internal"), !external, "{header}");
                assert_eq!(
                    header.contains(" alwaysinline"),
                    !size_attrs.contains("minsize"),
                    "only minsize should defer forced shadow inlining: {header}"
                );
                assert!(!header.contains(" inlinehint"), "{header}");
                assert!(!header.contains(" noinline"), "{header}");
                assert!(header.contains(size_attrs), "size attributes must survive");
            }
        }
    }

    #[test]
    fn minsize_preserves_native_root_hints_and_pre_statepoint_admission() {
        use crate::codegen::helpers::NativeRootsPin;
        for native in [false, true] {
            let _pin = if native {
                NativeRootsPin::native()
            } else {
                NativeRootsPin::shadow()
            };
            for external in [false, true] {
                let mut function = probe();
                function.force_inline = true;
                let header = function.define_header_with_size_attrs(external, " optsize minsize");
                assert_eq!(header.contains(" inlinehint"), native, "{header}");
                assert!(!header.contains(" alwaysinline"), "{header}");

                function.pre_statepoint_inline = true;
                let admitted = function.define_header_with_size_attrs(external, " optsize minsize");
                assert!(admitted.contains(" alwaysinline"), "{admitted}");
                assert!(!admitted.contains(" inlinehint"), "{admitted}");
            }
        }
    }

    #[test]
    fn minsize_preserves_explicit_noinline_and_hot_hint_requests() {
        let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
        let mut function = probe();
        function.force_inline = true;
        function.no_inline = true;
        assert!(function
            .define_header_with_size_attrs(false, " optsize minsize")
            .contains(" noinline"));
        function.no_inline = false;
        function.inline_hint = true;
        assert!(function
            .define_header_with_size_attrs(false, " optsize minsize")
            .contains(" inlinehint"));
    }

    /// The property that was actually lost, asserted directly (#7982) — in
    /// **both** lowerings, neither of them dark.
    ///
    /// The header/`to_ir` agreement test above cannot see this: with one shared
    /// renderer, dropping `gc "statepoint-example"` changes both sides
    /// identically and that test stays green. Verified by doing exactly that.
    ///
    /// The first version of this test read `native_stack_roots_enabled()` and
    /// branched on it. Under `cargo test` that predicate is false — no module
    /// has called `set_native_roots_for_target` — so the ON arm, the one that
    /// matters, never executed and the same sabotage passed a second time. That
    /// is the failure mode this whole change is about, reproduced inside its own
    /// test. `NativeRootsPin` exists for precisely this; both arms now run every
    /// time, and each carries a liveness assertion that its lowering was
    /// actually selected.
    #[test]
    fn the_gc_strategy_appears_exactly_when_the_function_asks_for_a_stack_map() {
        use crate::codegen::helpers::NativeRootsPin;
        const STRATEGY: &str = "gc \"statepoint-example\"";

        {
            let _native = NativeRootsPin::native();
            let plain = probe();
            assert!(
                !plain.define_header(false).contains(STRATEGY),
                "a function that never reserved a stack-map slot must not claim \
                 a GC strategy, even under the native-roots lowering"
            );

            let mut mapped = probe();
            mapped.enable_shadow_frame(0);
            assert!(
                mapped.reserve_shadow_slot().is_some(),
                "a shadow-framed function must yield a root slot"
            );
            assert_eq!(
                mapped.stack_map_slot_count, 1,
                "under the native-roots pin the reservation must take the \
                 stack-map path — otherwise the assertion below is vacuous"
            );
            assert!(
                mapped.define_header(false).contains(STRATEGY),
                "a stack-map function's define line MUST name the GC strategy. \
                 Without it RS4GC never runs on the module, which verifies, \
                 links and executes correctly on any program that does not \
                 collect while having NO precise roots at all — #7332's shape, \
                 and exactly what the in-process native backend shipped until \
                 #7982"
            );
        }

        {
            let _shadow = NativeRootsPin::shadow();
            let mut mapped = probe();
            mapped.enable_shadow_frame(0);
            assert!(
                mapped.reserve_shadow_slot().is_some(),
                "a shadow-framed function must yield a root slot in this \
                 lowering too"
            );
            assert_eq!(
                mapped.stack_map_slot_count, 0,
                "under the shadow-stack pin the reservation must NOT take the \
                 stack-map path"
            );
            assert!(
                !mapped.define_header(false).contains(STRATEGY),
                "the shadow-stack lowering must NOT name a GC strategy — RS4GC \
                 is not the backend in that build, and claiming it would run the \
                 pass over IR that has no addrspace(1) roots to rewrite"
            );
        }
    }

    /// A shadow frame that no slot write reaches roots nothing, so it renders
    /// no push and no pop (a specialized raw-i32 frame: sized for its
    /// parameter, which the `i32` rep never roots). The same frame renders
    /// both once one bind or set reaches it, in either entry region.
    #[test]
    fn shadow_frame_renders_only_when_a_slot_is_written() {
        use crate::codegen::helpers::NativeRootsPin;
        use crate::types::{DOUBLE, I32, I64, PTR};
        let _shadow = NativeRootsPin::shadow();
        let render = |post_init: bool, write: Option<&str>| {
            let mut f = probe();
            if post_init {
                f.enable_post_init_shadow_frame(2);
            } else {
                f.enable_shadow_frame(2);
            }
            let slot = f.alloca_entry(DOUBLE);
            let entry = f.create_block("entry");
            match write {
                Some("bind") => entry.call_void("js_shadow_slot_bind", &[(I32, "0"), (PTR, &slot)]),
                Some(_) => entry.call_void("js_shadow_slot_set", &[(I32, "1"), (I64, "0")]),
                None => {}
            }
            entry.ret(DOUBLE, "%a");
            f.to_ir()
        };
        for post_init in [false, true] {
            let unwritten = render(post_init, None);
            assert!(!unwritten.contains("@js_shadow_frame_enter"), "{unwritten}");
            assert!(!unwritten.contains("@js_shadow_frame_pop"), "{unwritten}");
            for write in ["bind", "set"] {
                let written = render(post_init, Some(write));
                assert!(
                    written.contains("call ptr @js_shadow_frame_enter(i32 2)"),
                    "{write}: {written}"
                );
                assert!(
                    written.contains("call void @js_shadow_frame_pop("),
                    "{write}: {written}"
                );
            }
        }
    }

    /// A shared helper (`linkonce_odr`) must stay foldable across modules when
    /// its unit is split: plain external made one strong copy per module, a
    /// duplicate-symbol link error on Mach-O.
    #[test]
    fn force_external_keeps_shared_helpers_foldable() {
        let mut f = probe();
        f.linkage = "linkonce_odr".to_string();
        let header = f.define_header(true);
        assert!(header.starts_with("define weak_odr "), "{header}");
        assert_eq!(
            f.define_header(false)
                .replacen("linkonce_odr ", "weak_odr ", 1),
            header
        );
    }

    /// `force_external` drops only the linkage keyword. The codegen-unit path
    /// depends on that and on nothing else changing.
    #[test]
    fn force_external_drops_linkage_and_leaves_every_other_attribute() {
        let mut f = probe();
        f.linkage = "internal".to_string();
        let internal = f.define_header(false);
        let external = f.define_header(true);
        assert!(internal.starts_with("define internal "));
        assert!(!external.contains("internal"));
        assert_eq!(
            internal.replacen("internal ", "", 1),
            external,
            "force_external must remove the linkage keyword and change nothing else"
        );
    }
}

/// The whole-function text passes that finish a function's rendering
/// (`LlFunction::to_ir_with_gc_leaf_callees`), decided by
/// [`LlFunction::text_finish`]. They are functions of the text alone, so a
/// unit layout can finish many functions' texts on worker threads.
pub(crate) struct TextFinish {
    name: String,
    /// `Some(slot count)` when precise roots lower to native stack maps.
    precise_roots: Option<u32>,
    annotate_leaf_calls: bool,
    retype_landing_pads: bool,
    rewrite_eh_phis: bool,
    /// The compilation's call-effect table the audited-leaf marking reads.
    gc_effects: Arc<crate::gc_call_effects::GcEffects>,
}

impl TextFinish {
    pub(crate) fn apply(&self, ir: String, gc_leaf_callees: &HashSet<String>) -> String {
        // A body without precise roots has no pass to run but the phi one, and
        // that one only when an invoke split a block.
        let splits = self.rewrite_eh_phis && ir.contains("eh.cont");
        if self.precise_roots.is_none() && !splits {
            return ir;
        }
        // Every pass below decides on the parsed form of a line; the text is
        // split and parsed here, once.
        let mut body = ir_line::Body::parse(ir);

        // Research backend: turn the existing shadow-slot binding IR into
        // native-frame stack maps only after lowering is complete, when every
        // lazily-reserved scalar root and every call site is visible.
        if let Some(slot_count) = self.precise_roots {
            lower_precise_roots_to_native_stack(
                &self.gc_effects,
                &mut body,
                &self.name,
                slot_count,
            );
        }

        // #8596: LLVM needs a statepoint at a caller edge exactly when the
        // transitive callee can reach collection. The whole-module analysis
        // proves direct generated callees that cannot; stamp those edges after
        // root lowering (which separately handles audited runtime helpers).
        // Unknown, indirect, cross-module and collecting callees remain
        // unmarked and therefore remain statepoints.
        if self.annotate_leaf_calls {
            crate::gc_call_effects::annotate_transitive_leaf_calls(&mut body, gc_leaf_callees);
        }
        // A root re-read with no safepoint since the previous one reuses its
        // launder output (`precise_roots/reload_reuse.rs`). After the leaf
        // stamping above, so a direct call the whole-module analysis proved
        // cannot collect does not end the stretch. Reading the root again is
        // always right, so only a build for speed looks for the reuse.
        if self.precise_roots.is_some() && crate::linker::builds_for_speed() {
            precise_roots::reload_reuse::reuse_root_reloads(&mut body);
        }

        // RS4GC uses the unwind destination's landing pad **as the token** for
        // the relocates it inserts on the exceptional edge, so
        // `statepoint-example` requires that pad to be `landingpad token`.
        // Perry emits the Itanium `{ ptr, i32 }` form, which makes RS4GC
        // produce `gc.relocate({ ptr, i32 } %lpad, ...)` and the verifier
        // reject the module — a try-carrying function simply fails to compile.
        //
        // Retyping is safe because the pad's value is dead: `try_stmt` emits it
        // purely to anchor the edge and branches straight on, taking the
        // exception from the runtime rather than the pad payload. Only the type
        // is load-bearing, and only to RS4GC.
        //
        // Conditioned on exactly the predicate `define_header` uses for the GC
        // strategy (#7982 moved that rendering into one place) — a function that
        // does not carry the strategy must keep the Itanium form, or its pad
        // becomes untypeable for ordinary EH lowering.
        if self.retype_landing_pads {
            retype_landing_pads_for_statepoints(&mut body);
        }

        // Invoke-EH (#7302): inline invoke splits move a block's true CFG
        // tail behind `eh.contN:` labels; phi incoming-edge labels captured
        // at emit time must follow. Runs last so it sees the streamed text.
        if splits {
            crate::eh_mode::rewrite_phi_predecessors(&mut body);
        }

        body.into_text()
    }
}

mod owned;
pub(crate) use owned::OwnedFunction;

impl LlFunction {
    pub(crate) fn defer_self_preinline(&mut self, statements: usize) {
        self.defer_self(statements, false);
    }
    pub(crate) fn defer_body_preinline(&mut self, statements: usize, symbol: String) {
        self.defer_body(statements, symbol, false);
    }
    pub(crate) fn defer_self_closed_target(&mut self, statements: usize) {
        self.defer_self(statements, true);
    }
    pub(crate) fn defer_body_closed_target(&mut self, statements: usize, symbol: String) {
        self.defer_body(statements, symbol, true);
    }
    fn defer_self(&mut self, statements: usize, closed_target: bool) {
        self.preinline_after_naming = Some(PreinlineAfterNaming::SelfBody {
            statements,
            name_bytes: self.name.len(),
            closed_target,
        });
    }
    fn defer_body(&mut self, statements: usize, symbol: String, closed_target: bool) {
        self.preinline_after_naming = Some(PreinlineAfterNaming::OtherBody {
            statements,
            symbol,
            closed_target,
        });
    }
    pub(crate) fn cancel_deferred_preinline(&mut self) {
        self.preinline_after_naming = None;
    }
    pub(crate) fn resolve_callable_preinline(&mut self, body_size: impl Fn(&str) -> Option<usize>) {
        use PreinlineAfterNaming::*;
        let Some(decision) = self.preinline_after_naming.take() else {
            return;
        };
        let guarded = matches!(decision, SelfBody { .. });
        let (size, statements, closed_target) = match decision {
            SelfBody {
                statements,
                name_bytes,
                closed_target,
            } => (
                Some(self.estimated_ir_bytes() - self.name.len() + name_bytes),
                statements,
                closed_target,
            ),
            OtherBody {
                statements,
                symbol,
                closed_target,
            } => (body_size(&symbol), statements, closed_target),
        };
        let admits = size.is_some_and(|size| {
            crate::codegen::helpers::guarded_specialization_admits_preinline(size, statements)
        });
        if closed_target {
            self.closed_target_preinline = admits;
        } else if admits {
            self.pre_statepoint_inline = true;
            self.guarded_preinline = guarded;
        }
    }
}
