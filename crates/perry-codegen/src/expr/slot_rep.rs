//! Representation-selection Phase 1 (RFC `docs/representation-selection-rfc.md`):
//! canonical unboxed i32 storage for proven-integer locals.
//!
//! ## The structural inversion
//!
//! Before this phase, a proven-integer local had a canonical NaN-boxed `double`
//! slot plus a *parallel* i32 shadow slot kept in sync by dual writes
//! (`needs_i32_slot` in `stmt/let_stmt.rs`). Post-`-O3` the loop-carried value
//! stayed a `phi double` with per-iteration `fptosi`/`sitofp` LLVM could not
//! remove — the canonical representation was still the box.
//!
//! Phase 1 flips it: for a local whose representation is proven `I32` (or
//! `U32`), the i32 slot in `ctx.i32_counter_slots` IS the canonical (and only)
//! storage. No double slot in `ctx.locals`, no dual writes, no shadow-stack GC
//! binding (the value is a number, never a pointer). A boxed double is
//! *materialized* (`sitofp` / `uitofp`) only at a genuinely-boxed use site.
//!
//! ## The mechanism (what Phase 2 builds on)
//!
//! - [`SlotRep`] is the seed of the RFC's representation lattice. `Boxed` is
//!   top and always sound; a local absent from `FnCtx::local_slot_reps` is
//!   `Boxed` (exactly the pre-phase behavior).
//! - `FnCtx::local_slot_reps: HashMap<u32, SlotRep>` maps LocalId → selected
//!   representation. Entries are only ever `I32`/`U32`; the alloca they refer
//!   to lives in `ctx.i32_counter_slots` (one slot registry for canonical and
//!   parallel-shadow slots — a single source of truth).
//! - All local loads/stores route through representation-aware helpers:
//!   [`canonical_local_i32_slot`] (rep + slot query),
//!   [`load_canonical_local_boxed`] (materialize a boxed double at a boxed use
//!   site), [`store_canonical_local_from_double`] (NaN-safe entry conversion
//!   into the i32 slot). Reads that want i32 keep loading the slot from
//!   `ctx.i32_counter_slots` directly — same as the shadow model.
//!
//! ## Eligibility
//!
//! Decided at the `Stmt::Let` site (`stmt/let_stmt.rs`): the existing proven
//! `needs_i32_slot` gate (`integer_locals` ∪ `unsigned_i32_locals`, restricted
//! to index-used / strictly-i32-bounded / unsigned locals, not boxed, not
//! module-global, init in range), MINUS locals referenced inside any closure
//! body (`repsel_closure_ref_locals` — the capture machinery stays on the boxed
//! protocol), and only in function contexts that allow it
//! (`repsel_context_allows_canonical_i32`: not async, not generator, not
//! `was_plain_async` — the async-to-generator transform boxes body locals).
//! Under-approximation is free: an ineligible local simply keeps today's
//! parallel-shadow (or plain boxed) lowering.
//!
//! ## Range soundness (audited 2026-07-27)
//!
//! - `strictly_i32_bounded_locals`: every write proven i32-range (greatest
//!   fixpoint; `++`/`--` disqualifies). Sound for canonical storage.
//! - `unsigned_i32_locals`: every write a top-level `>>> 0`; `++` disqualifies.
//!   u32 bit pattern round-trips; ordinary reads materialize with `uitofp`.
//! - `int_valued_ta_locals` (merged into `integer_locals`): every write i32 or
//!   a possibly-OOB int-TA read whose every observation is ToInt32-coercing;
//!   NaN-safe entry conversion (`toint32_wrap`) keeps OOB `undefined` → 0.
//! - `loop_bounded_i32_locals` (#7110/#7123): either a monotone induction
//!   variable whose reachable interval is a pair of compile-time i32 constants,
//!   or an accumulator whose literal entry magnitude plus every enclosing
//!   loop's trip-count bound times every write's step-magnitude bound fits i32.
//!   Both are real range arguments, not compatibility bounds: there is no
//!   reachable state in which the value leaves i32. Unknown loop counts and
//!   step expressions remain boxed; see `collectors/loop_bounded_i32.rs`.
//! - `integer_locals ∩ index_used_locals`: every write's EXACT value is
//!   proven inside i32 (`collectors/integer_locals.rs` exactness invariant):
//!   `Add/Sub/Mul` only by interval arithmetic over known operand ranges, a
//!   `for` step only by the loop guard that bounds it — statically, or through
//!   the overflow-exit lowering (`stmt/loops/overflow_exit/lower.rs::lower_overflow_exit_for`),
//!   which leaves the loop where the exact value would fail the guard. This
//!   bullet used to
//!   accept unproven `Add/Sub/Mul` chains on the argument that the pre-phase
//!   shadow model already read the i32 slot at every `LocalGet`. That made the
//!   wrap equally wrong in both models, not safe in either: `j = i * i` with
//!   `i = 46349` stored `-2146737495`, so `for (…; j <= n; j += i)` ran 46318
//!   times instead of zero and indexed with the wrapped value.
//!
//! Gated by `PERRY_CANONICAL_I32_LOCALS` (default on; `0`/`off`/`false`
//! reverts to the parallel-shadow model — keyed into the object cache).
//! `PERRY_REPSEL_DEBUG=1` prints one line per canonical local at compile time.

use std::collections::HashSet;

use super::FnCtx;
use crate::types::{DOUBLE, I32, I64};

/// Slot representation for a function-local binding. Seed of the RFC's
/// representation lattice — grows richer reps (F64, Ptr, …) in later phases.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SlotRep {
    /// NaN-boxed double slot in `ctx.locals` — today's default, always sound.
    /// Never stored in `local_slot_reps` (absent = Boxed); the variant exists
    /// so rep queries return a total answer.
    #[allow(dead_code)]
    Boxed,
    /// Canonical signed-i32 slot in `ctx.i32_counter_slots`; boxed reads
    /// materialize with `sitofp`.
    I32,
    /// Canonical u32-bit-pattern slot in `ctx.i32_counter_slots`; boxed reads
    /// materialize with `uitofp` so values above `INT32_MAX` stay observable
    /// as unsigned numbers.
    U32,
    /// Representation-selection Phase 3a: canonical string local,
    /// TAGGED-AT-REST. The slot (still the `ctx.locals` double alloca — the
    /// bits ARE the boxed form) always holds full NaN-box string bits:
    /// `STRING_TAG|ptr` for heap strings or inline `SHORT_STRING_TAG` SSO
    /// bits. Unlike `I32`/`U32` this rep does NOT move storage: boxed reads
    /// and writes are bit-identical to the pre-phase model, shadow-slot GC
    /// binding is unchanged (the mark/evacuation path is NaN-box-driven and
    /// already handles these bits), and every alias/refcount demote site
    /// keeps firing. What the rep buys is a compile-time PROOF consumed by
    /// the string-op lowerings (`+=` self-append, `.length`, `===`/`<`,
    /// `charCodeAt`-family): they tag-dispatch inline on the slot bits and
    /// call the raw string helpers directly on proven-heap handles instead
    /// of routing every operand through the opaque (and SSO-heap-
    /// materializing, number-coercing) `js_get_string_pointer_unified`.
    /// Every specialized site keeps a fallback arm with the legacy sequence,
    /// so a type-annotation lie degrades to today's behavior, never to a
    /// wrong-value coercion (RFC §5.5 acceptance contract).
    Str,
}

/// The context rule for a module-init / program-entry body.
///
/// ## History
///
/// Phase 1 (#6903) excluded both entry contexts (`codegen/entry.rs`) from
/// canonical selection wholesale, on the stated premise that "top-level locals
/// interleave with import/init machinery; the win lives in function bodies".
/// Phase 3a (#6909) copied the exclusion for `Str`. Neither commit records a
/// hazard — it is a scoping decision, and the premise is false for the corpus
/// Perry is measured on: 9 of the 17 `benchmarks/suite` workloads put their
/// entire hot loop at module top level, `08_string_concat`'s `result` being
/// Phase 3a's own motivating `+=` self-append shape (#7109).
///
/// ## Why lifting it for canonical i32/u32/Str is sound
///
/// An entry body is lowered by the same `stmt::lower_stmts_inner` as a function
/// body, into an ordinary straight-line LLVM function (`main` or
/// `<prefix>__init`). Every property that made the exclusion look necessary is
/// already covered by a value-level rule or is not a difference at all:
///
/// * **Module globals.** A top-level binding read from any function, method or
///   closure body — or exported — is backed by a `@perry_global_*` cell
///   (`codegen/module_globals_emit.rs`), and `!ctx.module_globals.contains_key`
///   has excluded those since Phase 1.
/// * **Block-scoped top-level lets that escape into a closure.** Those are not
///   globalized; they are boxed (`ctx.boxed_vars`) or land in
///   `repsel_closure_ref_locals` — two more pre-existing value-level rules.
/// * **The init prelude.** `mark_entry_init_boundary` splices post-init setup
///   after the GC/string-pool prelude; canonical slots are entry allocas with a
///   constant `store i32 0`, exactly like the boxed path's `TAG_UNDEFINED`
///   store, and both go through `entry_allocas_push_store`.
/// * **The module-init shadow frame.** `enable_module_init_shadow_frame` binds
///   only pointer-typed locals (`collect_pointer_typed_locals`). An `I32`/`U32`
///   local is a number and was never bound; a `Str` local does not move storage
///   at all, so its binding is untouched.
/// * **Top-level `await`.** Codegen lowers `Expr::Await` to an in-frame polling
///   loop — module init is never rewritten into a generator state machine, so
///   the async-to-generator hazard that `body_context_denial` guards does not
///   arise here.
/// * **Init unrolling.** `unroll_static_loops` refreshes local ids per copy, so
///   an unrolled init declares fresh bindings, same as an unrolled function.
/// * **Entry-only emission** (`emit_namespace_populator`,
///   `init_static_fields_*`, `emit_script_global_function_decls`,
///   `register_module_globals_as_gc_roots`) reads `@perry_global_*` cells and
///   never `ctx.locals`.
///
/// ## What was also excluded, and no longer is (#10769)
///
/// `Ptr<Shape>` receiver proofs used to be excluded here too. Phase 5a reused
/// `repsel_context_allows_canonical_i32` as its context gate, so lifting that
/// flag would have enabled guard-free `this.field` / `obj.field` lowering in
/// entry bodies as a side effect of an unrelated phase; the flag was split
/// (`repsel_context_allows_ptr_shape`) and `Entry` pinned its own arm off,
/// citing #6991 — "a compiled receiver goes stale across the
/// `globalThis`-population collection, which runs around module init".
///
/// **#6991 is closed.** It was fixed by #7249 (`64c1f56fb`) in the runtime, not
/// by this gate: `populate_global_this_builtins` now runs inside a
/// `GcSuppressScope`, because it builds an immortal object graph through raw
/// `*mut ObjectHeader` locals held across its own ~1.15 MB of allocations, so
/// under an 8 MB heap limit minor #0 landed in the middle of it. The closing
/// comment re-verified `test_gap_repsel_ptr_shape_locals` at 10/10 on the
/// evacuating arm and 3/3 under `PERRY_GC_ZEAL=1`, at 3.4x the movement level
/// the crash was observed at. The entry arm now derives `allows_ptr_shape` from
/// its knob like every other body (`expr/repsel_gates.rs`).
///
/// `MODULE_INIT_CONTEXT` is retained: it is still a rule name the
/// `--opt-report` renderer resolves, and removing a denial string would break
/// reports archived from older builds.
pub(crate) const MODULE_INIT_CONTEXT: &str = "module_init_context";

/// Why an ordinary body context forbids canonical (i32/u32/Str) selection, or
/// `None` when it permits it.
///
/// Structural reasons only — the `PERRY_CANONICAL_{I32,STR}_LOCALS` env gates
/// are deliberately NOT reported here. Those are bisection knobs, and their
/// `=0` arms must produce the same report entries as the default build minus
/// the selections, not a new class of denial the default build never emits.
pub(crate) fn body_context_denial(
    is_async: bool,
    is_generator: bool,
    was_plain_async: bool,
) -> Option<&'static str> {
    if is_async {
        Some("async_body")
    } else if is_generator {
        Some("generator_body")
    } else if was_plain_async {
        Some("was_plain_async_body")
    } else {
        None
    }
}

/// Whether the context-denial screens (`repsel_closure_ref_locals`,
/// `repsel_str_ineligible_locals`) should be collected even though the context
/// forbids selection: only when `--opt-report` is on AND there is a structural
/// reason to report. The screens are read exclusively behind the
/// `repsel_context_allows_*` flags, so populating them in a denied context
/// changes no emitted byte — it only makes the denial count exact, by not
/// counting locals a permitting context would have rejected anyway.
pub(crate) fn report_context_denial(denial: Option<&'static str>) -> bool {
    denial.is_some() && crate::opt_report::enabled()
}

/// `PERRY_CANONICAL_I32_LOCALS` gate. Enabled by default; `=0`/`off`/`false`
/// disables canonical-i32 storage selection, reverting eligible locals to the
/// parallel-shadow model. Mirrors `int_valued_ta_locals::enabled` and is keyed
/// into the object cache (`object_cache.rs`).
pub(crate) fn canonical_i32_locals_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_CANONICAL_I32_LOCALS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// `PERRY_CANONICAL_STR_LOCALS` gate (repsel Phase 3a). Enabled by default;
/// `=0`/`off`/`false` disables canonical-Str selection and every lowering it
/// gates (the `+=`/`length`/compare/char-scan fast arms and the inline
/// `StringRef` retag), reverting to the pre-phase IR byte-for-byte. Keyed
/// into the object cache (`object_cache.rs`).
pub(crate) fn canonical_str_locals_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_CANONICAL_STR_LOCALS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

fn repsel_debug_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| std::env::var("PERRY_REPSEL_DEBUG").as_deref() == Ok("1"))
}

/// Compile-time visibility: one stderr line per local that selected a
/// canonical representation (i32/u32/Str),
/// plus a process-wide running count. Only under `PERRY_REPSEL_DEBUG=1`.
pub(crate) fn note_canonical_local(ctx: &FnCtx<'_>, id: u32, name: &str, rep: SlotRep) {
    // `--opt-report` (#6952) shares this one call site with PERRY_REPSEL_DEBUG
    // so a canonical local can never show up in one mechanism and not the
    // other. `FnCtx` already knows the function and module; the region KIND is
    // taken from the ambient scope, because `FnCtx` does not carry it and a
    // hard-coded `Function` would now mislabel every module-init selection
    // (#7109) — the exact region whose promotions are the interesting ones.
    if crate::opt_report::enabled() {
        crate::opt_report::select_explicit(
            &ctx.source_function,
            crate::opt_report::current_region(),
            crate::opt_report::Position::Local,
            name,
            Some(id),
            crate::opt_report::Analysis::CanonicalSlot,
            &format!("{rep:?}"),
        );
    }
    if !repsel_debug_enabled() {
        return;
    }
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    eprintln!(
        "repsel: canonical-{rep:?} local '{name}' (id {id}) in {} [{}] (total {n})",
        ctx.source_function, ctx.module_slug
    );
}

/// The `--opt-report` denial for a local that satisfied every VALUE-level rule
/// of a canonical (i32/u32/Str) selection and lost only because the enclosing
/// context forbids the representation wholesale (#7106).
///
/// Counterpart to [`note_canonical_local`]: that records the wins, this records
/// the class of loss the report was previously blind to. A context gate is
/// taken before any per-value rule runs, so such a local used to produce no
/// entry at all — and an absent entry reads exactly like "this program had
/// nothing to promote". Eight of the eighteen census workloads (#7106) sat in
/// that state, every one of them because their hot loop is at module top level.
///
/// `loop_depth` is the number of loops open at the declaration, which is 0 for
/// a `for` counter (the target is pushed after its `Let` lowers) and ≥1 only
/// for a local declared inside a loop body. Reported as-is; it is context in
/// the JSON, never gated on.
/// Which value-level canonical-i32 rules a proven-integer local failed, in the
/// order the report should prefer to name them (#7106).
///
/// Every field is a rule the `Stmt::Let` eligibility conjunction already
/// evaluates; this only carries the individual verdicts out so the report can
/// say *which* one lost, instead of dropping the whole judgement on the floor.
pub(crate) struct CanonicalI32Denial {
    pub bigint: bool,
    pub init_out_of_range: bool,
    pub boxed_var: bool,
    pub module_global: bool,
    pub closure_referenced: bool,
    pub array_row_alias: bool,
    pub not_index_used_or_bounded: bool,
    /// The whole-program facts cover the local and give it no `I32`: its
    /// value has no int demand (#7128's `15_mandelbrot` counter), or the
    /// facts do not prove it an int32. Distinct from every other field
    /// here, which records a failure of the per-function proof.
    pub no_i32_consuming_use: bool,
    pub context: Option<&'static str>,
}

impl CanonicalI32Denial {
    /// `(rule, reason, tier, issue)` for the first failing rule, or `None` when
    /// nothing failed — which can only happen if a caller invokes this for a
    /// local that was in fact selected, so the report stays silent rather than
    /// inventing a denial.
    fn verdict(
        &self,
    ) -> Option<(
        &'static str,
        &'static str,
        crate::opt_report::Tier,
        Option<&'static str>,
    )> {
        use crate::opt_report::Tier;
        if self.bigint {
            return Some((
                "declared_bigint",
                "declared `bigint`; canonical i32 storage would lose the value",
                Tier::InherentlyPolymorphic,
                None,
            ));
        }
        if self.init_out_of_range {
            return Some((
                "init_outside_i32",
                "the initializer is an integer literal outside the i32 range",
                Tier::InherentlyPolymorphic,
                None,
            ));
        }
        if self.boxed_var {
            return Some((
                "boxed_var",
                "captured by reference into a boxed cell, so its storage is not \
                 the local slot",
                Tier::Fixable,
                None,
            ));
        }
        if self.module_global {
            return Some((
                "module_global",
                "a module-level binding, held in an `@perry_global_*` NaN-boxed \
                 LLVM global rather than a local slot",
                Tier::CompilerLimitation,
                Some(MODULE_GLOBAL_ISSUE),
            ));
        }
        if self.closure_referenced {
            return Some((
                "closure_referenced",
                "referenced from a nested closure; the capture machinery reads \
                 the boxed double slot",
                Tier::Fixable,
                None,
            ));
        }
        if self.array_row_alias {
            return Some((
                "array_row_alias",
                "aliases a flat-const array row, so it is array-valued rather \
                 than scalar",
                Tier::CompilerLimitation,
                None,
            ));
        }
        if self.not_index_used_or_bounded {
            return Some((
                "not_index_used_or_bounded",
                "proven integer-valued, but never used as an array index and \
                 not provably i32-bounded by either a constant-bounded loop \
                 induction interval (#7110) or a trip-count times \
                 step-magnitude accumulator bound (#7123). The factorial \
                 counterexample (`sum += i % 1000` over 1e8 iterations) reaches \
                 4.995e10, so an i32 slot would print a wrapped negative",
                Tier::CompilerLimitation,
                Some(NOT_BOUNDED_ISSUE),
            ));
        }
        if self.no_i32_consuming_use {
            return Some((
                "no_i32_consuming_use",
                "the whole-program facts give the local no I32 representation: \
                 no int consumer (an array index, a bitwise operand, \
                 `Math.imul`) is reachable from its value, or the facts do not \
                 prove it an int32. An i32 slot for a value that only feeds \
                 double arithmetic emits a `sitofp` per read and buys nothing \
                 (the +14.87% instructions #7128 measured on 15_mandelbrot)",
                Tier::CompilerLimitation,
                Some(NO_BENEFIT_ISSUE),
            ));
        }
        // Everything value-level passed; only the context gate is left.
        self.context.map(|rule| {
            let (reason, issue) = context_rule_text(rule);
            (rule, reason, Tier::CompilerLimitation, Some(issue))
        })
    }
}

/// Record why a proven-integer local did not get canonical-i32 storage.
pub(crate) fn deny_canonical_i32(ctx: &FnCtx<'_>, id: u32, name: &str, denial: CanonicalI32Denial) {
    if !crate::opt_report::enabled() {
        return;
    }
    let Some((rule, reason, tier, issue)) = denial.verdict() else {
        return;
    };
    crate::opt_report::deny(crate::opt_report::Denial {
        position: crate::opt_report::Position::Local,
        name,
        local_id: Some(id),
        analysis: crate::opt_report::Analysis::CanonicalSlot,
        rule,
        reason,
        tier,
        issue,
        loop_depth: u32::try_from(ctx.loop_targets.len()).unwrap_or(u32::MAX),
        detail: Some(String::from("would have selected I32/U32")),
        byte_offset: None,
    });
}

/// Tracking issue for "a module-level binding can never take a canonical slot".
///
/// This pointed at #7109 until #10803. #7109 is a *different* mechanism — the
/// module-init / program-entry context gate, which `MODULE_INIT_CONTEXT` below
/// still cites correctly — and it is closed, as is #10774 which lifted that
/// gate. A reader who followed this denial's own pointer therefore landed on a
/// closed issue about something else and could reasonably conclude the
/// module-global class was already handled; that is how one optimisation pass
/// came to record module-global storage as "less important".
const MODULE_GLOBAL_ISSUE: &str = "#10803";
/// Tracking issue for the index-use / i32-bound precondition.
const NOT_BOUNDED_ISSUE: &str = "#7123";
/// Tracking issue for the profitability refusal — the one denial in this list
/// that is not a failed proof.
const NO_BENEFIT_ISSUE: &str = "#7128";

/// `(reason, issue)` for a context-level denial rule.
fn context_rule_text(rule: &str) -> (&'static str, &'static str) {
    match rule {
        MODULE_INIT_CONTEXT => (
            "module-init / program-entry bodies are excluded from canonical \
             storage selection wholesale (codegen/entry.rs), so no per-value \
             rule ran for this local",
            "#7109",
        ),
        "async_body" | "was_plain_async_body" => (
            "async bodies route every body local through a shared mutable cell \
             (the async-to-generator transform), which the canonical model must \
             not touch",
            "#6328",
        ),
        _ => (
            "generator bodies route every body local through a shared mutable \
             cell, which the canonical model must not touch",
            "#6328",
        ),
    }
}

/// `Ptr<Shape>` consumption rule: the object was scalar-replaced, so there is
/// no object left for the representation to be applied to.
///
/// Not a defect. Scalar replacement (`collectors/escape_news.rs`) is a strictly
/// better outcome than promotion when it applies — the allocation disappears
/// entirely — and the two passes are complementary: one in-loop field store is
/// enough to flip a workload from scalar-replaced to `Ptr<Shape>`-consumed.
/// What is a defect is that it is INDISTINGUISHABLE in the report from a
/// promotion that was wasted, and the two mean opposite things.
pub(crate) const PTR_SHAPE_SCALAR_REPLACED: &str = "scalar_replaced";

/// `Ptr<Shape>` consumption rule: the proven local is never itself the object
/// of a property access, so no representation-selection lowering ever consults
/// it (#10793).
///
/// A candidate survives rule 2 only through uses that PRESERVE containment: a
/// bare `return <local>`, a contained `A.push(<local>)` into an
/// element-shape-proven array (#7034 §3), and single-`Let` alias bindings. Any
/// other bare reference disqualifies it. So a selected local whose uses are
/// exclusively of that kind is proven and then has nowhere to spend the proof.
/// `buildRows`'s `row` in `benchmarks/app-patterns/kernels/batch.ts` is the
/// corpus example: its only use is `rows.push(row)`. The field reads happen
/// later, through the array's own element-shape fact, on a different value.
///
/// This is the mechanism `repsel_census.check_unconsumed_is_explained` called
/// "a promotion with no access site at all is dropped by nobody" and then
/// tolerated as an unnamed residue. Nobody is a mechanism; it just had no
/// recorder. #10769 made that visible by CONSUMING `batch`'s other wasted
/// promotion (`totals`, until then dropped by [`MODULE_INIT_CONTEXT`]), which
/// left this residue as the workload's only wasted promotion — and a wasted
/// promotion that names no rule is indistinguishable from an honest zero, which
/// is the one state that census exists to refuse.
///
/// Not a defect in the analysis: the proof is sound and costs a report entry,
/// not an emitted byte. The defect was that it looked exactly like a promotion
/// codegen had silently refused to apply.
pub(crate) const PTR_SHAPE_NO_ACCESS_SITE: &str = "no_access_site";

/// A region owns slot/representation authority; an older unguarded receiver
/// route must not bypass its live ShapeId and store admission.
pub(crate) const PTR_SHAPE_REGION_AUTHORITY: &str = "region_shape_authority";

/// `(reason, issue)` for a rule that stopped a *selected* `Ptr<Shape>` proof
/// from being consumed by codegen.
pub(crate) fn ptr_shape_context_rule_text(rule: &str) -> (&'static str, &'static str) {
    match rule {
        PTR_SHAPE_REGION_AUTHORITY => (
            "the admitted loop/body region owns slot and representation authority: \
             its live ShapeId guard and store admission replace the unguarded \
             receiver route at this access. Class provenance consumed by an \
             emitted static-region access is reported separately",
            "#10884 (P8 region handoff)",
        ),
        MODULE_INIT_CONTEXT => (
            "module-init / program-entry bodies set \
             `repsel_context_allows_canonical_i32: false` (codegen/entry.rs), and \
             `FnCtx::ptr_shape_receiver_fact` returns None for the whole body when \
             that flag is clear — so the shape proof was made, counted as a win, \
             and then dropped at every access site",
            "#7109",
        ),
        PTR_SHAPE_SCALAR_REPLACED => (
            "the object was scalar-replaced (collectors/escape_news.rs): its fields \
             became allocas and the allocation was deleted, so no property access \
             ever reaches a representation-selection lowering. A better outcome \
             than promotion, but the report counted a promotion that emitted \
             nothing",
            PTR_SHAPE_SCALAR_REPLACED_ISSUE,
        ),
        PTR_SHAPE_NO_ACCESS_SITE => (
            "the local is never itself the object of a property access: every use \
             that survived rule 2 is containment-preserving (a bare `return`, a \
             contained `A.push(x)` into an element-shape-proven array, an alias \
             binding), so no representation-selection lowering ever consults the \
             fact. The proof is sound and cost nothing to emit — it simply had \
             nowhere to be spent",
            PTR_SHAPE_NO_ACCESS_SITE_ISSUE,
        ),
        _ => (
            "async / generator bodies set `repsel_context_allows_canonical_i32: \
             false`, and `FnCtx::ptr_shape_receiver_fact` returns None for the \
             whole body when that flag is clear — the async-to-generator transform \
             owns those body locals",
            "#6328",
        ),
    }
}

/// Tracking issue for the scalar-replacement consumption mechanism.
const PTR_SHAPE_SCALAR_REPLACED_ISSUE: &str = "#7115";

/// Tracking issue for the no-access-site consumption mechanism.
const PTR_SHAPE_NO_ACCESS_SITE_ISSUE: &str = "#10793";

pub(crate) fn deny_canonical_context(
    ctx: &FnCtx<'_>,
    id: u32,
    name: &str,
    rule: &'static str,
    rep: SlotRep,
) {
    if !crate::opt_report::enabled() {
        return;
    }
    let (reason, issue) = context_rule_text(rule);
    crate::opt_report::deny(crate::opt_report::Denial {
        position: crate::opt_report::Position::Local,
        name,
        local_id: Some(id),
        analysis: crate::opt_report::Analysis::CanonicalSlot,
        rule,
        reason,
        tier: crate::opt_report::Tier::CompilerLimitation,
        issue: Some(issue),
        loop_depth: u32::try_from(ctx.loop_targets.len()).unwrap_or(u32::MAX),
        detail: Some(format!("would have selected {rep:?}")),
        byte_offset: None,
    });
}

/// Rep + i32 slot for a canonical-i32 local; `None` when the local's slot
/// representation is `Boxed` (absent from the rep map). The slot is looked up
/// in `ctx.i32_counter_slots` — the single slot registry shared with the
/// parallel-shadow model; a rep entry without a registered slot is a compiler
/// bug (the Let site inserts both together).
pub(crate) fn canonical_local_i32_slot(ctx: &FnCtx<'_>, id: u32) -> Option<(String, SlotRep)> {
    let rep = *ctx.local_slot_reps.get(&id)?;
    debug_assert!(!matches!(rep, SlotRep::Boxed), "Boxed rep is never stored");
    // Phase 3a: a canonical-Str local has no i32 slot — its storage is the
    // ordinary `ctx.locals` double alloca (tagged-at-rest). Every i32-rep
    // query site (LocalGet materialize, LocalSet store, Update, loops,
    // capture write-back) must treat it as "not canonical-i32" and fall
    // through to the plain boxed path, which is bit-exact for Str.
    if matches!(rep, SlotRep::Str) {
        return None;
    }
    let slot = ctx
        .i32_counter_slots
        .get(&id)
        .cloned()
        .expect("canonical-i32 local must have a registered i32 slot");
    Some((slot, rep))
}

/// True when `id` selected the Phase 3a canonical-Str representation: the
/// local's `ctx.locals` slot provably holds NaN-box STRING bits (heap
/// `STRING_TAG` or inline SSO) on every proven-string write, and the
/// string-op lowerings may tag-dispatch on those bits directly.
pub(crate) fn local_is_canonical_str(ctx: &FnCtx<'_>, id: u32) -> bool {
    matches!(ctx.local_slot_reps.get(&id), Some(SlotRep::Str))
}

/// True when `id` selected canonical-i32/u32 storage (NOT Str — Str keeps
/// the plain double slot). Use instead of `local_slot_reps.contains_key`
/// wherever the follow-up action assumes an i32 slot exists.
pub(crate) fn local_rep_is_canonical_i32(ctx: &FnCtx<'_>, id: u32) -> bool {
    matches!(
        ctx.local_slot_reps.get(&id),
        Some(SlotRep::I32 | SlotRep::U32)
    )
}

/// Materialize the boxed-double view of a canonical-i32 local at a boxed use
/// site: one `sitofp` (`uitofp` for `U32`). Returns `None` for Boxed locals.
pub(crate) fn load_canonical_local_boxed(ctx: &mut FnCtx<'_>, id: u32) -> Option<String> {
    let (slot, rep) = canonical_local_i32_slot(ctx, id)?;
    let blk = ctx.block();
    let raw = blk.load(I32, &slot);
    Some(match rep {
        SlotRep::U32 => blk.uitofp(I32, &raw, DOUBLE),
        _ => blk.sitofp(I32, &raw, DOUBLE),
    })
}

/// Store an already-lowered boxed double into a canonical-i32 local's slot,
/// keeping the NaN-safe entry conversion (the #6898 trap): a possibly-non-
/// finite value (an OOB int-typed-array read is a NaN-boxed `undefined`) must
/// enter the slot as spec `ToInt32` — raw `fptosi` of a NaN is poison on
/// x86-64. `rhs` (when available) lets known-finite writes keep the cheaper
/// `fptosi→i64→trunc`, bit-identical for signed-i32-range values; pass
/// `None` for values of unknown provenance (always `toint32_wrap`).
///
/// Returns `true` when the local was canonical and the store was emitted.
pub(crate) fn store_canonical_local_from_double(
    ctx: &mut FnCtx<'_>,
    id: u32,
    value: &str,
    rhs: Option<&perry_hir::Expr>,
) -> bool {
    let Some((slot, _rep)) = canonical_local_i32_slot(ctx, id) else {
        return false;
    };
    // An interval-proven int32 local: the value is an exact int32.
    if let Some(v_i32) = crate::codegen::facts_int32_locals::store_from_double(ctx, value, id, rhs)
    {
        ctx.block().store(I32, &v_i32, &slot);
        return true;
    }
    let known_i32_range = rhs.is_some_and(|e| super::is_known_i32_range(ctx, e));
    let v_i32 = if known_i32_range {
        let v_i64 = ctx.block().fptosi(DOUBLE, value, I64);
        ctx.block().trunc(I64, &v_i64, I32)
    } else {
        ctx.toint32_wrap(value)
    };
    ctx.block().store(I32, &v_i32, &slot);
    true
}

/// Locals referenced (read or written) anywhere inside a nested closure body —
/// including a closure's explicit capture list. Phase 1 keeps every such local
/// on the boxed protocol: closure capture creation snapshots the double slot,
/// and the capture/writeback machinery assumes it exists. Under-approximating
/// eligibility here is free.
/// Phase 3a eligibility pre-pass: locals that must NOT select the
/// canonical-Str representation, computed once per function body before
/// lowering (ctx-free — runs at `FnCtx` build time, so it works from
/// declared `Stmt::Let` types + syntax only and under-approximates freely).
///
/// A local is marked ineligible when any of these hold:
///
/// - **Non-string-proven write**: some `LocalSet(id, v)` where `v` is not
///   syntactically a definite string (mirrors
///   `type_analysis::strings::string_value_is_runtime_guaranteed`, minus the
///   ctx-dependent arms), or any `Update` (++/--) on it.
/// - **Compare hazard** (mirrors `compare.rs`'s `other_side_is_any`
///   demote): the local appears on one side of an equality compare whose
///   other side is not itself a proven string — the static `string` type
///   may be a lie there (the NestJS `token === name` shape), so the local
///   keeps the fully generic model.
/// - **Catch binding**: `catch (e)` bindings rebind exceptional values of
///   unknown representation.
///
/// Closure bodies are NOT walked: closure-referenced locals are excluded
/// wholesale via `collect_closure_referenced_locals` (same as Phase 1),
/// which sees explicit capture lists too.
pub(crate) fn collect_canonical_str_ineligible_locals(stmts: &[perry_hir::Stmt]) -> HashSet<u32> {
    use perry_hir::{Expr, Stmt};

    // Forward pass: ids declared `let x: string` / `let x = "lit"` — the
    // set syntactic string-ness of `LocalGet` operands is judged against.
    let mut declared_str: HashSet<u32> = HashSet::new();
    fn scan_declared(stmts: &[Stmt], out: &mut HashSet<u32>) {
        for stmt in stmts {
            match stmt {
                Stmt::Let { id, ty, init, .. } => {
                    let ty_str = matches!(
                        ty,
                        perry_hir::types::Type::String | perry_hir::types::Type::StringLiteral(_)
                    );
                    let init_str = init
                        .as_ref()
                        .is_some_and(|e| matches!(e, Expr::String(_) | Expr::WtfString(_)));
                    if ty_str || init_str {
                        out.insert(*id);
                    }
                }
                Stmt::If {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    scan_declared(then_branch, out);
                    if let Some(e) = else_branch {
                        scan_declared(e, out);
                    }
                }
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => scan_declared(body, out),
                Stmt::For { init, body, .. } => {
                    if let Some(i) = init {
                        scan_declared(std::slice::from_ref(i), out);
                    }
                    scan_declared(body, out);
                }
                Stmt::Labeled { body, .. } => scan_declared(std::slice::from_ref(body), out),
                Stmt::Try {
                    body,
                    catch,
                    finally,
                    ..
                } => {
                    scan_declared(body, out);
                    if let Some(c) = catch {
                        scan_declared(&c.body, out);
                    }
                    if let Some(f) = finally {
                        scan_declared(f, out);
                    }
                }
                Stmt::Switch { cases, .. } => {
                    for c in cases {
                        scan_declared(&c.body, out);
                    }
                }
                Stmt::Expr(_)
                | Stmt::Return(_, _)
                | Stmt::Throw(_)
                | Stmt::Break
                | Stmt::Continue
                | Stmt::LabeledBreak(_)
                | Stmt::LabeledContinue(_)
                | Stmt::PreallocateBoxes(_)
                | Stmt::PreallocateTdzBoxes(_)
                | Stmt::ReleaseBoxes(_) => {}
            }
        }
    }
    scan_declared(stmts, &mut declared_str);

    // Ctx-free mirror of `string_value_is_runtime_guaranteed` for the write / compare
    // scans. Method calls whose NAME also exists on Array/Object (`slice`,
    // `concat`, `replace`, …) additionally require a syntactically-string
    // RECEIVER — name-only matching would classify `arr.slice()` as a
    // string write and skip the exclusion. Only the number-formatting /
    // universal-ToString family (`toString`/`toFixed`/`toPrecision`/
    // `toExponential`) stays name-only, mirroring
    // `string_value_is_runtime_guaranteed`. A misclassification here is a missed
    // exclusion, not a correctness break (every specialized lowering
    // re-checks the runtime tag and falls back) — but keeping the scan
    // honest keeps ineligible locals off the canonical rep.
    fn syntactic_str(e: &Expr, declared: &HashSet<u32>) -> bool {
        match e {
            Expr::String(_)
            | Expr::WtfString(_)
            | Expr::StringCoerce(_)
            | Expr::TemplateStringCoerce(_)
            | Expr::TypeOf(_) => true,
            Expr::LocalGet(id) => declared.contains(id),
            Expr::Binary {
                op: perry_hir::BinaryOp::Add,
                left,
                right,
                ..
            } => syntactic_str(left, declared) || syntactic_str(right, declared),
            Expr::Conditional {
                then_expr,
                else_expr,
                ..
            } => syntactic_str(then_expr, declared) && syntactic_str(else_expr, declared),
            Expr::Call { callee, .. } | Expr::RegionCall { callee, .. } => match callee.as_ref() {
                Expr::PropertyGet {
                    object, property, ..
                } => match property.as_str() {
                    "toString" | "toFixed" | "toPrecision" | "toExponential" => true,
                    "toLowerCase" | "toUpperCase" | "trim" | "trimStart" | "trimEnd" | "slice"
                    | "substring" | "substr" | "charAt" | "repeat" | "replace" | "replaceAll"
                    | "padStart" | "padEnd" | "concat" | "normalize" => {
                        syntactic_str(object, declared)
                    }
                    _ => false,
                },
                _ => false,
            },
            _ => false,
        }
    }

    struct Scan<'a> {
        declared: &'a HashSet<u32>,
        out: HashSet<u32>,
    }
    impl Scan<'_> {
        fn expr(&mut self, e: &Expr) {
            match e {
                Expr::LocalSet(id, v) => {
                    if !syntactic_str(v, self.declared) {
                        self.out.insert(*id);
                    }
                }
                Expr::Update { id, .. } => {
                    self.out.insert(*id);
                }
                Expr::Compare {
                    op:
                        perry_hir::CompareOp::Eq
                        | perry_hir::CompareOp::Ne
                        | perry_hir::CompareOp::LooseEq
                        | perry_hir::CompareOp::LooseNe,
                    left,
                    right,
                    ..
                } => {
                    if let Expr::LocalGet(id) = left.as_ref() {
                        if !syntactic_str(right, self.declared) {
                            self.out.insert(*id);
                        }
                    }
                    if let Expr::LocalGet(id) = right.as_ref() {
                        if !syntactic_str(left, self.declared) {
                            self.out.insert(*id);
                        }
                    }
                }
                _ => {}
            }
            // Do not descend into closure bodies: closure-referenced locals
            // are excluded wholesale by `collect_closure_referenced_locals`.
            if !matches!(e, Expr::Closure { .. }) {
                perry_hir::walker::walk_expr_children(e, &mut |child| self.expr(child));
            }
        }
        fn stmts(&mut self, stmts: &[Stmt]) {
            for s in stmts {
                self.stmt(s);
            }
        }
        fn stmt(&mut self, s: &Stmt) {
            match s {
                Stmt::Expr(e) | Stmt::Throw(e) => self.expr(e),
                Stmt::Return(Some(e), _) => self.expr(e),
                Stmt::Let { init: Some(e), .. } => self.expr(e),
                Stmt::If {
                    condition,
                    then_branch,
                    else_branch,
                } => {
                    self.expr(condition);
                    self.stmts(then_branch);
                    if let Some(eb) = else_branch {
                        self.stmts(eb);
                    }
                }
                Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                    self.expr(condition);
                    self.stmts(body);
                }
                Stmt::For {
                    init,
                    condition,
                    update,
                    body,
                } => {
                    if let Some(i) = init {
                        self.stmt(i);
                    }
                    if let Some(c) = condition {
                        self.expr(c);
                    }
                    if let Some(u) = update {
                        self.expr(u);
                    }
                    self.stmts(body);
                }
                Stmt::Labeled { body, .. } => self.stmt(body),
                Stmt::Try {
                    body,
                    catch,
                    finally,
                    ..
                } => {
                    self.stmts(body);
                    if let Some(c) = catch {
                        if let Some((catch_id, _)) = &c.param {
                            self.out.insert(*catch_id);
                        }
                        self.stmts(&c.body);
                    }
                    if let Some(f) = finally {
                        self.stmts(f);
                    }
                }
                Stmt::Switch {
                    discriminant,
                    cases,
                    ..
                } => {
                    self.expr(discriminant);
                    for c in cases {
                        if let Some(t) = &c.test {
                            self.expr(t);
                        }
                        self.stmts(&c.body);
                    }
                }
                Stmt::Return(None, _)
                | Stmt::Let { init: None, .. }
                | Stmt::Break
                | Stmt::Continue
                | Stmt::LabeledBreak(_)
                | Stmt::LabeledContinue(_)
                | Stmt::PreallocateBoxes(_)
                | Stmt::PreallocateTdzBoxes(_)
                | Stmt::ReleaseBoxes(_) => {}
            }
        }
    }
    let mut scan = Scan {
        declared: &declared_str,
        out: HashSet::new(),
    };
    scan.stmts(stmts);
    scan.out
}

pub(crate) fn collect_closure_referenced_locals(stmts: &[perry_hir::Stmt]) -> HashSet<u32> {
    let mut closures: Vec<(perry_hir::types::FuncId, perry_hir::Expr)> = Vec::new();
    let mut seen: HashSet<perry_hir::types::FuncId> = HashSet::new();
    crate::collectors::collect_closures_in_stmts(stmts, &mut seen, &mut closures);
    let mut out: HashSet<u32> = HashSet::new();
    for (_id, closure) in &closures {
        if let perry_hir::Expr::Closure { body, captures, .. } = closure {
            for c in captures {
                out.insert(*c);
            }
            crate::collectors::collect_ref_ids_in_stmts(body, &mut out);
        }
    }
    out
}

#[cfg(test)]
mod repsel_denial_tests {
    use super::*;

    /// Nothing failed at all: a caller that asks about a SELECTED local must
    /// not get a denial invented for it.
    fn passing() -> CanonicalI32Denial {
        CanonicalI32Denial {
            bigint: false,
            init_out_of_range: false,
            boxed_var: false,
            module_global: false,
            closure_referenced: false,
            array_row_alias: false,
            not_index_used_or_bounded: false,
            no_i32_consuming_use: false,
            context: None,
        }
    }

    #[test]
    fn a_local_that_failed_nothing_produces_no_denial() {
        assert!(passing().verdict().is_none());
    }

    #[test]
    fn the_context_gate_is_reported_when_every_value_rule_passed() {
        let d = CanonicalI32Denial {
            context: Some(MODULE_INIT_CONTEXT),
            ..passing()
        };
        let (rule, _, _, issue) = d.verdict().expect("a context denial");
        assert_eq!(rule, MODULE_INIT_CONTEXT);
        assert_eq!(issue, Some("#7109"));
    }

    /// The regression this exists to prevent: a top-level loop counter that is
    /// index-used and otherwise fully eligible must name the CONTEXT, not fall
    /// silently out of the report. This is `11_prime_sieve`'s `i`/`j`.
    #[test]
    fn an_index_used_top_level_counter_names_the_module_init_rule() {
        let d = CanonicalI32Denial {
            not_index_used_or_bounded: false,
            context: Some(MODULE_INIT_CONTEXT),
            ..passing()
        };
        assert_eq!(d.verdict().map(|v| v.0), Some(MODULE_INIT_CONTEXT));
    }

    /// An accumulator with no provable trip-count/magnitude product at module
    /// top level fails BOTH rules. The value-level one is more actionable, so
    /// it wins.
    #[test]
    fn a_value_rule_outranks_the_context_rule() {
        let d = CanonicalI32Denial {
            not_index_used_or_bounded: true,
            context: Some(MODULE_INIT_CONTEXT),
            ..passing()
        };
        let (rule, _, tier, issue) = d.verdict().expect("a value-level denial");
        assert_eq!(rule, "not_index_used_or_bounded");
        assert_eq!(tier, crate::opt_report::Tier::CompilerLimitation);
        assert_eq!(issue, Some("#7123"));
    }

    /// Precedence is total and ordered: with every rule failing at once, the
    /// most actionable one is named.
    #[test]
    fn precedence_is_stable_when_several_rules_fail() {
        let all = CanonicalI32Denial {
            bigint: true,
            init_out_of_range: true,
            boxed_var: true,
            module_global: true,
            closure_referenced: true,
            array_row_alias: true,
            not_index_used_or_bounded: true,
            no_i32_consuming_use: true,
            context: Some(MODULE_INIT_CONTEXT),
        };
        assert_eq!(all.verdict().map(|v| v.0), Some("declared_bigint"));

        let order = [
            ("declared_bigint", "init_outside_i32"),
            ("init_outside_i32", "boxed_var"),
            ("boxed_var", "module_global"),
            ("module_global", "closure_referenced"),
            ("closure_referenced", "array_row_alias"),
            ("array_row_alias", "not_index_used_or_bounded"),
            ("not_index_used_or_bounded", "no_i32_consuming_use"),
        ];
        let mut d = all;
        for (named, next) in order {
            assert_eq!(d.verdict().map(|v| v.0), Some(named));
            match named {
                "declared_bigint" => d.bigint = false,
                "init_outside_i32" => d.init_out_of_range = false,
                "boxed_var" => d.boxed_var = false,
                "module_global" => d.module_global = false,
                "closure_referenced" => d.closure_referenced = false,
                "array_row_alias" => d.array_row_alias = false,
                "not_index_used_or_bounded" => d.not_index_used_or_bounded = false,
                _ => unreachable!(),
            }
            assert_eq!(d.verdict().map(|v| v.0), Some(next));
        }
    }

    /// #7128: a local that passed every range proof and lost only to the
    /// facts' int demand names that, and not the context gate — otherwise
    /// `15_mandelbrot`'s `iter` would report `module_init_context`, which is
    /// exactly the rule #7121 removed, sending the next reader back to a bug
    /// that is already fixed.
    #[test]
    fn the_profitability_refusal_outranks_the_context_rule() {
        let d = CanonicalI32Denial {
            no_i32_consuming_use: true,
            context: Some(MODULE_INIT_CONTEXT),
            ..passing()
        };
        let (rule, _, _, issue) = d.verdict().expect("a profitability denial");
        assert_eq!(rule, "no_i32_consuming_use");
        assert_eq!(issue, Some("#7128"));
    }

    /// …but a failed PROOF still outranks a failed benefit check: "we cannot"
    /// is more fundamental, and more actionable, than "we should not".
    #[test]
    fn a_failed_range_proof_outranks_the_profitability_refusal() {
        let d = CanonicalI32Denial {
            not_index_used_or_bounded: true,
            no_i32_consuming_use: true,
            ..passing()
        };
        assert_eq!(d.verdict().map(|v| v.0), Some("not_index_used_or_bounded"));
    }

    /// Body-context reasons map onto stable rule names; a permitting context
    /// yields `None` so no denial is recorded for an ordinary sync body.
    #[test]
    fn body_contexts_map_to_stable_rule_names() {
        assert_eq!(body_context_denial(false, false, false), None);
        assert_eq!(body_context_denial(true, false, false), Some("async_body"));
        assert_eq!(
            body_context_denial(false, true, false),
            Some("generator_body")
        );
        assert_eq!(
            body_context_denial(false, false, true),
            Some("was_plain_async_body")
        );
    }

    /// The screens are only collected when there is a structural reason AND
    /// the report is on — an ordinary build must do no extra walking.
    #[test]
    fn screens_are_not_collected_without_a_structural_reason() {
        assert!(!report_context_denial(None));
    }
}
