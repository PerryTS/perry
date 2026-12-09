use perry_hir::{ArrayElement, Expr, ObjectPart, Stmt};
use std::collections::{HashMap, HashSet};

/// Native specialization facts collected once per lowered HIR region.
///
/// A native region is a module init body, function, method, static method, or
/// closure after all HIR transforms have run and before LLVM lowering starts.
/// The graph is deliberately conservative: it only records facts consumed by
/// existing native optimizations, and every consumer must keep the normal
/// JSValue/NaN-boxed fallback at dynamic boundaries.
#[derive(Debug, Clone, Default)]
pub(crate) struct TypeFacts {
    pub representation: RepresentationFacts,
    pub arrays: ArrayFacts,
    pub effect: EffectFacts,
    pub integer_range: IntegerRangeFacts,
    pub bounds: BoundsFacts,
    pub alias_noalias: AliasNoAliasFacts,
    pub escape: EscapeFacts,
    // #854: in-progress native-region fact subgraph; populated by the collector
    // (Debug field) but not yet consumed by a codegen pass.
    #[allow(dead_code)]
    pub purity: PurityFacts,
    pub platform_constants: PlatformConstantFacts,
    // #854: in-progress native-region fact subgraph; populated by the collector
    // (Debug field) but not yet consumed by a codegen pass.
    #[allow(dead_code)]
    pub shape_stability: ShapeStabilityFacts,
    pub materialization_hazards: MaterializationHazardFacts,
}

pub(crate) type NativeRegionFactGraph = TypeFacts;

#[derive(Debug, Clone, Default)]
pub(crate) struct RepresentationFacts {
    pub integer_locals: HashSet<u32>,
    /// Locals that are integer-valued within **i64** range but NOT provably
    /// within i32 range, mapped to a conservative `log2(|value|)` bound.
    ///
    /// Deliberately separate from `integer_locals`, which is an i32-RANGE set
    /// feeding i32 shadow slots (`needs_i32_slot`) — widening that would place
    /// an i32-overflowing value into an i32 slot. The `%` fast path converts to
    /// i64 and only needs i64-range integrality, so it consults this set too.
    /// See `collectors/int_valued_i64_locals.rs`. This is the ONLY consumer.
    pub int_valued_i64_locals: std::collections::HashMap<u32, u32>,
    pub unsigned_i32_locals: HashSet<u32>,
    /// Locals whose runtime value provably can never be a BigInt (every write
    /// is a non-BigInt expression). Seeds `is_provably_not_bigint`, which gates
    /// the inline non-BigInt bitwise fast path. See `collect_not_bigint_locals`.
    pub not_bigint_locals: HashSet<u32>,
    /// The `int_valued_ta_locals` subset of `integer_locals` (#6898): every
    /// write is i32-producing OR a possibly-OOB int-kind typed-array read, and
    /// every observation is ToInt32-coercing. Retained separately because that
    /// whole-function observation proof makes canonical-i32 storage (repsel
    /// Phase 1) output-invariant even when the local is neither index-used nor
    /// strictly-i32-bounded — the box `slot.ts` mix shape (`let l = P[0]` from
    /// an Int32Array PARAM, bitwise-only updates and observations).
    pub int_valued_ta_locals: HashSet<u32>,
    /// Locals proven to stay inside i32 range by the monotone loop-induction
    /// argument (#7110): single literal initialiser, every write a step whose
    /// direction agrees with a constant-bounded guard on the immediately
    /// enclosing loop, both interval endpoints inside i32. Like
    /// `int_valued_ta_locals` this is a canonical-storage-only admission term
    /// — it never widens the parallel-shadow `needs_i32_slot` gate. See
    /// `collectors/loop_bounded_i32.rs`.
    pub loop_bounded_i32_locals: HashSet<u32>,
    /// `for` counters in `integer_locals` only through the overflow-exit rule
    /// (`collectors/exact_i32_range.rs::overflow_exit_counter`): their init or
    /// step is lowered with overflow checks that leave the loop
    /// (`stmt/loops.rs::lower_overflow_exit_for`). Lowering them any other way
    /// would store a wrapped value.
    pub overflow_exit_counters: HashSet<u32>,
    /// #9363: accumulators whose `acc = acc + <byte read>` chain provably
    /// stays below 2^53, so the update's `fadd` may carry `reassoc` and the
    /// reduction can be split into parallel partial sums. Same trip-count
    /// proof as `loop_bounded_i32_locals`, weaker conclusion — it changes no
    /// storage decision, only an FMF flag. See `collectors/loop_bounded_i32.rs`.
    pub reassociable_f64_accumulators: HashSet<u32>,
    /// The intervals and integer constants behind `loop_bounded_i32_locals`,
    /// for a consumer that needs the numbers rather than the verdict:
    /// `concat_site_cache.rs` gives a `"literal" + value` site a per-site
    /// table only when the value is proven small. Runs independently of the
    /// canonical-i32 gate for the same reason as
    /// `reassociable_f64_accumulators`: it is not a storage decision.
    pub loop_induction: super::loop_bounded_i32::LoopInductionFacts,
    /// #8105: locals whose value is a JS **Number by construction** — every
    /// write (the `let` initialiser and every later assignment) is an
    /// expression the spec guarantees evaluates to a Number.
    ///
    /// This is the reassignment-tolerant counterpart to
    /// `FnCtx::stable_local_type_proof`, which answers `None` for any local
    /// that is ever written again. `let x = 0.0; … x = x * x - y * y + cx;`
    /// therefore had NO numeric proof at all, so every `x * x` bailed to the
    /// BigInt-aware `js_dynamic_mul` — six opaque calls per iteration of
    /// `15_mandelbrot`'s inner loop.
    ///
    /// The proof is structural, never a declared type (Perry does not enforce
    /// annotations): see `collect_number_by_construction_locals`.
    pub number_by_construction_locals: HashSet<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArrayKindFact {
    PackedI32,
    PackedU32,
    PackedF64,
    PackedValue,
    HoleyValue,
    Unknown,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ArrayFacts {
    pub local_kinds: HashMap<u32, ArrayKindFact>,
    pub length_stable_locals: HashSet<u32>,
    pub noalias_locals: HashSet<u32>,
    /// #7469: array locals whose element layout is declarable **once, at the
    /// allocation site**, as all-pointer — an `[]` literal binding whose every
    /// store in this region is a push of a by-construction heap pointer. See
    /// `collectors/all_pointer_arrays.rs` for the four admission terms and for
    /// why this fact governs *profitability* rather than the soundness of the
    /// elided per-store note (which the emitted header test owns).
    pub all_pointer_element_locals: HashSet<u32>,
    /// Array binding -> exact element class from the E1--E5 containment
    /// proof. Unlike a TypeScript annotation, this proves the array was born
    /// empty, receives only same-class fresh allocations, stays dense, and
    /// never escapes to an unbounded mutator.
    pub exact_element_classes: HashMap<u32, String>,
    /// Array binding -> fields whose slots remain raw f64 for every element,
    /// proven from the complete reachable-store set of its E1--E5 group.
    pub exact_numeric_element_fields: HashMap<u32, HashSet<String>>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct EffectFacts {
    pub unknown_call_escape: bool,
    pub async_microtask_escape: bool,
    pub array_length_mutation_locals: HashSet<u32>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct IntegerRangeFacts {
    pub index_used_locals: HashSet<u32>,
    pub strictly_i32_bounded_locals: HashSet<u32>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct BoundsFacts {
    pub range_seed_locals: HashSet<u32>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct AliasNoAliasFacts {
    pub known_noalias_buffer_locals: HashSet<u32>,
    /// Fresh locals accessed through interior data pointers in this region.
    /// Passing a boxed receiver to a call has its own, shorter root lifetime.
    pub interior_byte_locals: HashSet<u32>,
    /// The `known_noalias_buffer_locals` whose every use is sealed: nothing
    /// can observe their `.buffer`, so nothing can rebind or detach them.
    pub sealed_buffer_locals: HashSet<u32>,
    /// The exposed `known_noalias_buffer_locals` whose every exposing use is a
    /// statement of their own body: trusted until the first such statement.
    pub late_exposed_buffer_locals: HashSet<u32>,
    /// Locals that always hold a Number, BigInt or `undefined`: keys an owned
    /// typed array can take through the guarded view tier without reaching
    /// its `buffer` getter. See `collectors/numeric_key_locals.rs`.
    pub numeric_key_locals: HashSet<u32>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct EscapeFacts {
    pub non_escaping_news: HashMap<u32, String>,
    pub non_escaping_new_used_fields: HashMap<u32, HashSet<String>>,
    pub non_escaping_arrays: HashMap<u32, u32>,
    pub non_escaping_array_used_indices: HashMap<u32, HashSet<u32>>,
    pub non_escaping_array_length_only_indices: HashMap<u32, HashSet<u32>>,
    pub fusible_uppercase_locals: HashSet<u32>,
    pub suffix_cursor_locals: HashSet<u32>,
    pub non_escaping_object_literals: HashMap<u32, Vec<String>>,
    pub non_escaping_object_literal_used_fields: HashMap<u32, HashSet<String>>,
    /// #9843, the fourth member of this family: `for (let {segment: O} of
    /// X.segment(q))` sites whose segment RECORD provably never escapes, so
    /// the loop can drive a native cursor instead of materialising one record
    /// per grapheme (census site 1 — 172,032 allocations per 400-character cc
    /// reply, the largest single site by count).
    ///
    /// Populated but not yet consumed: the lowering waits on the runtime's
    /// view-mode entry points (`INTERFACE_segments_view.md` §9b). Same
    /// in-progress shape as `PurityFacts` / `ShapeStabilityFacts` above.
    #[allow(dead_code)]
    pub segment_for_of_sites: Vec<super::segview::SegmentForOfSite>,
    /// LIFE G1: the body's lifetime claims (check builds only, else empty).
    pub life_claims: std::sync::Arc<super::life_claims::LifeClaims>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PurityFacts {
    // #854: in-progress purity subgraph; populated (Debug field) but no codegen
    // consumer reads it yet.
    #[allow(dead_code)]
    pub pure_helper_function_ids: HashSet<u32>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PlatformConstantFacts {
    pub constants: HashMap<u32, f64>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ShapeStabilityFacts {
    // #854: in-progress shape-stability subgraph; populated (Debug field) but no
    // codegen consumer reads it yet.
    #[allow(dead_code)]
    pub scalar_replaceable_object_locals: HashSet<u32>,
    /// Representation-selection Phase 3b: function-locals proven to hold
    /// exactly one object of a statically-immutable shape for their entire
    /// lifetime (`collectors/ptr_shape.rs`). Consumers: guard-free fixed-
    /// offset field access (`expr/property_get.rs`, `expr/property_set.rs`)
    /// and unguarded direct method dispatch
    /// (`lower_call/property_get/dynamic_dispatch.rs`).
    pub shape_proven_ptr_locals: HashMap<u32, super::PtrShapeLocal>,
    /// #11759 (c′): locals bound to a repeatable class declaration's guarded
    /// `new`, proven up to the class TEMPLATE (`ShapeProof::lineage`). Only
    /// their `numeric_fields` are consumed, as a fact about the VALUES read
    /// from those fields; never a layout or dispatch license.
    pub shape_lineage_locals: HashMap<u32, super::PtrShapeLocal>,
    /// Fresh-object containment facts consumed exclusively by guarded
    /// argument-shape clone routes. This map remains available in modules
    /// with shape barriers, so it must never license guard-free field access:
    /// its consumer (`FnCtx::ptr_shape_argument_route_fact`) pairs it with a
    /// mandatory runtime class+ShapeId guard.
    pub guarded_argument_route_locals: HashMap<u32, super::PtrShapeLocal>,
    /// Representation-selection Phase 4a.3: function-locals proven to satisfy
    /// the `Ptr<NumArray>` invariants (raw-f64-or-hole slots, never-shrinking
    /// length, no stale-binding path) for their entire lifetime
    /// (`collectors/ptr_numarray.rs`). Consumers: guard-free element access
    /// in `expr/index_get.rs` / `expr/index_set.rs` at sites with an
    /// additional per-site in-bounds proof.
    pub num_array_locals: HashMap<u32, super::NumArrayLocal>,
    /// Object model step 3: `const` bindings (module-wide ids) proven to hold
    /// exactly an instance of one class
    /// (`spec_abi_sites::single_binding_families`).
    pub exact_class_bindings: HashMap<u32, String>,
    /// Object model step 3: `const` bindings to `Object.create(P)` -> the
    /// binding id of `P`, their one known prototype holder.
    pub ocreate_holder_bindings: HashMap<u32, u32>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct MaterializationHazardFacts {
    pub initially_known_hazard_locals: HashSet<u32>,
}

#[allow(dead_code)] // accessor set over TypeFacts; each codegen pass reads a subset
impl TypeFacts {
    pub(crate) fn integer_locals(&self) -> &HashSet<u32> {
        &self.representation.integer_locals
    }

    pub(crate) fn int_valued_i64_locals(&self) -> &std::collections::HashMap<u32, u32> {
        &self.representation.int_valued_i64_locals
    }

    pub(crate) fn unsigned_i32_locals(&self) -> &HashSet<u32> {
        &self.representation.unsigned_i32_locals
    }

    pub(crate) fn int_valued_ta_locals(&self) -> &HashSet<u32> {
        &self.representation.int_valued_ta_locals
    }

    pub(crate) fn loop_bounded_i32_locals(&self) -> &HashSet<u32> {
        &self.representation.loop_bounded_i32_locals
    }

    pub(crate) fn overflow_exit_counters(&self) -> &HashSet<u32> {
        &self.representation.overflow_exit_counters
    }

    pub(crate) fn reassociable_f64_accumulators(&self) -> &HashSet<u32> {
        &self.representation.reassociable_f64_accumulators
    }

    pub(crate) fn loop_induction(&self) -> &super::loop_bounded_i32::LoopInductionFacts {
        &self.representation.loop_induction
    }

    pub(crate) fn not_bigint_locals(&self) -> &HashSet<u32> {
        &self.representation.not_bigint_locals
    }

    pub(crate) fn number_by_construction_locals(&self) -> &HashSet<u32> {
        &self.representation.number_by_construction_locals
    }

    pub(crate) fn array_kind(&self, local_id: u32) -> ArrayKindFact {
        self.arrays
            .local_kinds
            .get(&local_id)
            .copied()
            .unwrap_or(ArrayKindFact::Unknown)
    }

    pub(crate) fn proves_packed_f64_array(&self, local_id: u32) -> bool {
        self.array_kind(local_id) == ArrayKindFact::PackedF64
            && self.proves_noalias_array(local_id)
            && self.proves_array_length_stable(local_id)
            && !self.has_materialization_hazard(local_id)
    }

    /// #6011: packed-f64 eligibility for arrays *written* by the range-guarded
    /// versioned loop. Unlike [`Self::proves_packed_f64_array`] this does NOT
    /// require length stability — an `arr[i] = …` in the loop body marks the
    /// local as length-mutating even though the range guard proves every such
    /// store is in-bounds (and therefore length-preserving) at loop entry.
    /// Kind + noalias + no-hazard is what the guarded store path needs.
    pub(crate) fn packed_f64_eligible_for_guarded_store(&self, local_id: u32) -> bool {
        self.array_kind(local_id) == ArrayKindFact::PackedF64
            && self.proves_noalias_array(local_id)
            && !self.has_materialization_hazard(local_id)
    }

    pub(crate) fn proves_packed_i32_array(&self, local_id: u32) -> bool {
        self.array_kind(local_id) == ArrayKindFact::PackedI32
            && self.proves_noalias_array(local_id)
            && self.proves_array_length_stable(local_id)
            && !self.has_materialization_hazard(local_id)
    }

    pub(crate) fn proves_packed_u32_array(&self, local_id: u32) -> bool {
        self.array_kind(local_id) == ArrayKindFact::PackedU32
            && self.proves_noalias_array(local_id)
            && self.proves_array_length_stable(local_id)
            && !self.has_materialization_hazard(local_id)
    }

    pub(crate) fn proves_array_length_stable(&self, local_id: u32) -> bool {
        self.arrays.length_stable_locals.contains(&local_id)
    }

    pub(crate) fn proves_noalias_array(&self, local_id: u32) -> bool {
        self.arrays.noalias_locals.contains(&local_id)
    }

    /// #7469: this array local's element layout may be declared all-pointer at
    /// its allocation site, and its proven-pointer pushes may then elide the
    /// per-store layout note behind the emitted header test. See
    /// `collectors/all_pointer_arrays.rs`.
    pub(crate) fn declares_all_pointer_elements(&self, local_id: u32) -> bool {
        self.arrays.all_pointer_element_locals.contains(&local_id)
    }

    pub(crate) fn exact_element_class(&self, local_id: u32) -> Option<&str> {
        self.arrays
            .exact_element_classes
            .get(&local_id)
            .map(String::as_str)
    }

    pub(crate) fn exact_numeric_element_fields(&self, local_id: u32) -> Option<&HashSet<String>> {
        self.arrays.exact_numeric_element_fields.get(&local_id)
    }

    pub(crate) fn array_length_mutation_locals(&self) -> &HashSet<u32> {
        &self.effect.array_length_mutation_locals
    }

    pub(crate) fn has_unknown_call_escape(&self) -> bool {
        self.effect.unknown_call_escape
    }

    pub(crate) fn has_async_microtask_escape(&self) -> bool {
        self.effect.async_microtask_escape
    }

    pub(crate) fn index_used_locals(&self) -> &HashSet<u32> {
        &self.integer_range.index_used_locals
    }

    pub(crate) fn strictly_i32_bounded_locals(&self) -> &HashSet<u32> {
        &self.integer_range.strictly_i32_bounded_locals
    }

    pub(crate) fn range_seed_locals(&self) -> &HashSet<u32> {
        &self.bounds.range_seed_locals
    }

    pub(crate) fn known_noalias_buffer_locals(&self) -> &HashSet<u32> {
        &self.alias_noalias.known_noalias_buffer_locals
    }

    pub(crate) fn interior_byte_locals(&self) -> &HashSet<u32> {
        &self.alias_noalias.interior_byte_locals
    }

    pub(crate) fn sealed_buffer_locals(&self) -> &HashSet<u32> {
        &self.alias_noalias.sealed_buffer_locals
    }

    pub(crate) fn late_exposed_buffer_locals(&self) -> &HashSet<u32> {
        &self.alias_noalias.late_exposed_buffer_locals
    }

    pub(crate) fn numeric_key_locals(&self) -> &HashSet<u32> {
        &self.alias_noalias.numeric_key_locals
    }

    pub(crate) fn compile_time_constants(&self) -> &HashMap<u32, f64> {
        &self.platform_constants.constants
    }

    pub(crate) fn life_claims(&self) -> std::sync::Arc<super::life_claims::LifeClaims> {
        self.escape.life_claims.clone()
    }

    pub(crate) fn non_escaping_news(&self) -> &HashMap<u32, String> {
        &self.escape.non_escaping_news
    }

    pub(crate) fn non_escaping_new_used_fields(&self) -> &HashMap<u32, HashSet<String>> {
        &self.escape.non_escaping_new_used_fields
    }

    pub(crate) fn non_escaping_arrays(&self) -> &HashMap<u32, u32> {
        &self.escape.non_escaping_arrays
    }

    pub(crate) fn non_escaping_array_used_indices(&self) -> &HashMap<u32, HashSet<u32>> {
        &self.escape.non_escaping_array_used_indices
    }

    pub(crate) fn non_escaping_array_length_only_indices(&self) -> &HashMap<u32, HashSet<u32>> {
        &self.escape.non_escaping_array_length_only_indices
    }

    pub(crate) fn suffix_cursor_locals(&self) -> &HashSet<u32> {
        &self.escape.suffix_cursor_locals
    }

    pub(crate) fn fusible_uppercase_locals(&self) -> &HashSet<u32> {
        &self.escape.fusible_uppercase_locals
    }

    pub(crate) fn non_escaping_object_literals(&self) -> &HashMap<u32, Vec<String>> {
        &self.escape.non_escaping_object_literals
    }

    pub(crate) fn non_escaping_object_literal_used_fields(&self) -> &HashMap<u32, HashSet<String>> {
        &self.escape.non_escaping_object_literal_used_fields
    }

    pub(crate) fn materialization_hazard_locals(&self) -> &HashSet<u32> {
        &self.materialization_hazards.initially_known_hazard_locals
    }

    pub(crate) fn proves_i32_lowering(&self, local_id: u32) -> bool {
        self.representation.integer_locals.contains(&local_id)
            || self
                .integer_range
                .strictly_i32_bounded_locals
                .contains(&local_id)
    }

    pub(crate) fn proves_unsigned_i32_lowering(&self, local_id: u32) -> bool {
        self.representation.unsigned_i32_locals.contains(&local_id)
    }

    pub(crate) fn proves_bounds_range_seed(&self, local_id: u32) -> bool {
        self.bounds.range_seed_locals.contains(&local_id)
    }

    pub(crate) fn proves_noalias_buffer(&self, local_id: u32) -> bool {
        self.alias_noalias
            .known_noalias_buffer_locals
            .contains(&local_id)
    }

    pub(crate) fn proves_pure_helper(&self, function_id: u32) -> bool {
        self.purity.pure_helper_function_ids.contains(&function_id)
    }

    pub(crate) fn platform_constant(&self, local_id: u32) -> Option<f64> {
        self.platform_constants.constants.get(&local_id).copied()
    }

    pub(crate) fn scalar_replaceable_object_locals(&self) -> &HashSet<u32> {
        &self.shape_stability.scalar_replaceable_object_locals
    }

    /// Representation-selection Phase 3b: the shape-proof fact for a local,
    /// when it is a proven `Ptr<Shape>` local (`collectors/ptr_shape.rs`).
    pub(crate) fn shape_proven_ptr_local(&self, local_id: u32) -> Option<&super::PtrShapeLocal> {
        self.shape_stability.shape_proven_ptr_locals.get(&local_id)
    }

    /// #11759 (c′): the template-lineage fact for a local bound to a
    /// repeatable class declaration's guarded `new` (`ShapeProof::lineage`).
    pub(crate) fn shape_lineage_local(&self, local_id: u32) -> Option<&super::PtrShapeLocal> {
        self.shape_stability.shape_lineage_locals.get(&local_id)
    }

    pub(crate) fn guarded_argument_route_local(
        &self,
        local_id: u32,
    ) -> Option<&super::PtrShapeLocal> {
        self.shape_stability
            .guarded_argument_route_locals
            .get(&local_id)
    }

    /// Representation-selection Phase 4a.3: the numeric-array proof for a
    /// local, when it is a proven `Ptr<NumArray>` local
    /// (`collectors/ptr_numarray.rs`).
    pub(crate) fn num_array_local(&self, local_id: u32) -> Option<&super::NumArrayLocal> {
        self.shape_stability.num_array_locals.get(&local_id)
    }

    pub(crate) fn proves_scalar_replacement(&self, local_id: u32) -> bool {
        self.shape_stability
            .scalar_replaceable_object_locals
            .contains(&local_id)
            || self.escape.non_escaping_arrays.contains_key(&local_id)
    }

    pub(crate) fn has_materialization_hazard(&self, local_id: u32) -> bool {
        self.materialization_hazards
            .initially_known_hazard_locals
            .contains(&local_id)
    }
}

/// Build the full native-region fact graph in one pass boundary.
///
/// Some subgraphs still delegate to established focused collectors; this
/// function is the single contract used by codegen entry points so new native
/// consumers do not need to rediscover facts independently.
#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_type_facts(
    stmts: &[Stmt],
    params: &[perry_hir::Param],
    flat_const_ids: &HashSet<u32>,
    clamp_fn_ids: &HashSet<u32>,
    arg_dependent_clamp_fn_ids: &HashSet<u32>,
    boxed_vars: &HashSet<u32>,
    module_globals: &HashMap<u32, String>,
    binding_types: &HashMap<u32, perry_hir::types::Type>,
    classes: &HashMap<String, &perry_hir::Class>,
    compile_time_constants: &HashMap<u32, f64>,
    module_dispatch: &super::ModuleDispatchFacts,
    spec_ta_lens: &HashMap<u32, i64>,
    spec_ta_params: &HashSet<u32>,
    spec_i32_params: &HashSet<u32>,
    spec_numeric_params: &HashSet<u32>,
    spec_number_array_params: &HashSet<u32>,
    module_global_proven_types: &HashMap<u32, perry_hir::types::Type>,
    proven_int32: &HashSet<u32>,
) -> TypeFacts {
    // #7700: which locals hold a NUMBER, so a `u8[k]` keyed on one is a byte
    // read rather than a property read. Computed once here because
    // `binding_types` covers only params and module globals — the body `let`s,
    // above all the counter in `for (let i = …) sum += buf[i]`, have to be
    // walked for or the hottest buffer shape loses its i32 representation.
    let numeric_locals = super::collect_numeric_typed_locals(stmts, params, binding_types);
    // #10418: computed ahead of the integer-local proofs, which may treat a
    // bitwise result as an int32 only when it cannot be a BigInt.
    let not_bigint =
        super::not_bigint_locals::NotBigIntFacts::collect(stmts, params, binding_types);
    let (mut integer_locals, overflow_exit_counters) =
        super::integer_locals::collect_integer_locals_and_exits(
            stmts,
            flat_const_ids,
            clamp_fn_ids,
            arg_dependent_clamp_fn_ids,
            &numeric_locals,
            spec_i32_params,
            &not_bigint,
        );
    // Native-i32 residency for integer-valued locals whose init/writes include a
    // possibly-out-of-bounds INT typed-array element read or a numeric-array
    // read backed by a specialized entry guard (bcryptjs `_encipher` Feistel
    // accumulators `l`/`r`). Sound only under a whole-function observation
    // constraint — see `int_valued_ta_locals`. Gated by
    // `PERRY_INT_VALUED_LOCALS` (keyed into the object cache). Boxed / module-
    // global locals are excluded (they never take the i32 shadow slot and would
    // only pollute the fact for other consumers).
    let mut int_valued_ta_locals: HashSet<u32> = HashSet::new();
    if super::int_valued_ta_locals::enabled() {
        let extra = super::int_valued_ta_locals::collect_int_valued_ta_locals(
            stmts,
            params,
            binding_types,
            spec_ta_lens,
            spec_number_array_params,
            &not_bigint,
        );
        // `--opt-report` (#6952) / promotion census (#7106): the win column
        // for this analysis, recorded at the ONE site where a candidate
        // actually becomes a fact, so the report can never claim a promotion
        // the codegen did not take (or miss one it did). Both name walks are
        // skipped entirely when the report is off.
        let (names, depths) = if crate::opt_report::enabled() {
            (
                super::ptr_shape_report::local_names(stmts),
                super::ptr_shape_report::loop_depths(stmts),
            )
        } else {
            (HashMap::new(), HashMap::new())
        };
        for id in extra {
            if !boxed_vars.contains(&id) && !module_globals.contains_key(&id) {
                integer_locals.insert(id);
                // Retained as its own fact for repsel Phase 1 eligibility —
                // see `RepresentationFacts::int_valued_ta_locals`.
                int_valued_ta_locals.insert(id);
                if crate::opt_report::enabled() {
                    let fallback = format!("<local {id}>");
                    let name = names.get(&id).map(String::as_str).unwrap_or(&fallback);
                    crate::opt_report::select(
                        crate::opt_report::Position::Local,
                        name,
                        Some(id),
                        crate::opt_report::Analysis::IntValuedTa,
                        "IntValued",
                        depths.get(&id).copied().unwrap_or(0),
                        None,
                    );
                }
            }
        }
    }
    let unsigned_i32_locals = super::i32_locals::collect_unsigned_i32_locals(stmts);
    // #7110: the monotone loop-induction i32 range proof. Skipped entirely when
    // canonical selection is off, so the `PERRY_CANONICAL_I32_LOCALS=0`
    // bisection arm reproduces the pre-phase model with no analysis run at all.
    let loop_bounded_i32_locals = if crate::expr::canonical_i32_locals_enabled() {
        super::loop_bounded_i32::collect_loop_bounded_i32_locals(stmts, compile_time_constants)
    } else {
        HashSet::new()
    };
    // #9363: the reassociation admission runs independently of the canonical
    // i32 gate — it is not a storage decision, so `PERRY_CANONICAL_I32_LOCALS=0`
    // must not silently disable it.
    let reassociable_f64_accumulators =
        super::loop_bounded_i32::collect_reassociable_f64_accumulators(
            stmts,
            compile_time_constants,
        );
    let loop_induction =
        super::loop_bounded_i32::collect_loop_induction_facts(stmts, compile_time_constants);
    // #7123: this set now includes accumulators whose integer-ness and full
    // range were proved together (for example `sum += i % 1000`). The older
    // integer provenance collector deliberately does not accept bare `%`, so
    // feed the stronger fact into its downstream consumers explicitly. This
    // is a consequence of the range proof, not an additional assumption.
    integer_locals.extend(loop_bounded_i32_locals.iter().copied());
    // The whole-program interval proof (`codegen/facts_int32_locals.rs`):
    // every value the local holds is an int32, so it is integer-valued and
    // i32-bounded by that proof alone (beside the loop-bounded one above).
    integer_locals.extend(proven_int32.iter().copied());
    let not_bigint_locals = not_bigint.into_locals();
    let (mut array_facts, effect_facts, materialization_hazards) =
        collect_array_facts(stmts, params, module_globals, binding_types);
    // #7469: at-allocation all-pointer element-layout declaration candidates.
    array_facts.all_pointer_element_locals =
        super::all_pointer_arrays::collect_all_pointer_array_locals(
            stmts,
            boxed_vars,
            module_globals,
        );
    let index_used_locals = super::index_uses::collect_index_used_locals(stmts);
    // Repsel Phase 1: under `PERRY_CANONICAL_I32_LOCALS` (default on), a
    // proven in-window const int-typed-array element load counts as a STRICT
    // i32 write (`let l = P[0]` with a literal-length `Int32Array` view) —
    // the same judgment that already seeds `integer_locals`. Off, the view
    // map is empty and the strictness judgment is bit-identical to before.
    let strict_int_ta_views = if crate::expr::canonical_i32_locals_enabled() {
        super::integer_locals::collect_const_int_ta_views(stmts)
    } else {
        HashMap::new()
    };
    let mut strictly_i32_bounded_locals = super::i32_locals::collect_strictly_i32_bounded_locals(
        stmts,
        &integer_locals,
        flat_const_ids,
        clamp_fn_ids,
        strict_int_ta_views,
        &numeric_locals,
    );
    strictly_i32_bounded_locals.extend(proven_int32.iter().copied());
    let non_escaping_news = super::escape_news::collect_non_escaping_news(
        stmts,
        boxed_vars,
        module_globals,
        classes,
        module_dispatch,
    );
    let non_escaping_new_used_fields =
        super::escape_news::collect_non_escaping_new_used_fields(stmts, &non_escaping_news);
    let non_escaping_arrays =
        super::escape_arrays::collect_non_escaping_arrays(stmts, boxed_vars, module_globals);
    let non_escaping_array_used_indices =
        super::escape_arrays::collect_non_escaping_array_used_indices(stmts, &non_escaping_arrays);
    let non_escaping_array_length_only_indices =
        super::escape_arrays::collect_non_escaping_array_length_only_indices(
            stmts,
            &non_escaping_arrays,
        );
    let suffix_cursor_locals = super::suffix_strings::collect(stmts, boxed_vars, module_globals);
    let fusible_uppercase_locals = super::uppercase_strings::collect_fusible_uppercase_locals(
        stmts,
        &non_escaping_arrays,
        &non_escaping_array_used_indices,
        &non_escaping_array_length_only_indices,
    );
    let non_escaping_object_literals = super::escape_objects::collect_non_escaping_object_literals(
        stmts,
        boxed_vars,
        module_globals,
    );
    let non_escaping_object_literal_used_fields =
        super::escape_objects::collect_non_escaping_object_literal_used_fields(
            stmts,
            &non_escaping_object_literals,
        );
    let life_claims = super::life_census::observe(
        stmts,
        boxed_vars,
        module_globals,
        &super::life_census::Scalar {
            news: &non_escaping_news,
            objects: &non_escaping_object_literals,
            arrays: &non_escaping_arrays,
        },
    );
    // #9843: the segment-record member of the escape family. Cheap by
    // construction — `collect_segment_for_of_sites` walks the region only
    // when it holds a `for…of` whose subject is an `X.segment(q)` call.
    let segment_for_of_sites = super::segview::collect_segment_for_of_sites(stmts);
    let scalar_replaceable_object_locals = non_escaping_news
        .keys()
        .chain(non_escaping_object_literals.keys())
        .copied()
        .collect();
    // Representation-selection Phase 3b, #7034 §3: element-shape-proven local
    // arrays. Purely syntactic, and computed FIRST —
    // `collect_shape_proven_ptr_locals` consumes the facts (push containment,
    // `A[i]` provenance, group integrity) and never re-enters this analysis,
    // so the two passes cannot recurse.
    let element_shape_facts = super::ptr_shape_elements::collect_element_shape_facts(
        stmts,
        boxed_vars,
        module_globals,
        classes,
        module_dispatch,
    );
    array_facts.exact_element_classes = element_shape_facts.proven_array_classes();
    // Representation-selection Phase 3b: shape-proven pointer locals. Gated
    // on `PERRY_PTR_SHAPE_LOCALS` and the module-wide §5.2 barrier scan
    // inside the collector.
    let super::ptr_shape::ShapeProof {
        exact: shape_proven_ptr_locals,
        element_fields: exact_numeric_element_fields,
        lineage: shape_lineage_locals,
    } = super::ptr_shape::collect_shape_proven_ptr_locals_and_element_fields(
        stmts,
        boxed_vars,
        module_globals,
        classes,
        module_dispatch,
        &not_bigint_locals,
        &element_shape_facts,
        spec_numeric_params,
    );
    array_facts.exact_numeric_element_fields = exact_numeric_element_fields;

    // #8105 / #10777: locals that hold a JS Number by construction.
    //
    // MOVED here from before `collect_shape_proven_ptr_locals`. The old
    // position asked "is `h` Number-producing?" for `h = h + o.a` BEFORE `o`'s
    // receiver proof existed, so `expr_numeric_by_construction`'s `PropertyGet`
    // arm — gated on a tracked member — could never fire, and the accumulator
    // was never admitted however completely `o`'s shape was proven. A probe on
    // the `+` routing decision reported `left=LocalGet(num=false)
    // right=PropertyGet(num=true)`: the slot was proven and the local was not.
    //
    // The move is a pure reordering — nothing between the two positions
    // consumes this fact and the computation has no side effects. The comment
    // it replaces claimed the early position kept the fact alive under
    // `PERRY_PTR_SHAPE_LOCALS=0`; that still holds, because an empty
    // `shape_proven_ptr_locals` yields empty inputs below and the fixpoint then
    // computes exactly what it computed before.
    //
    // #11759 (c′): a repeatable class declaration's guarded `new` is proven
    // only up to its template (`ShapeProof::lineage`); which of its fields
    // hold a Number is a template fact, so it feeds this proof and nothing
    // that relies on one class object's layout.
    let (nbc_shape_members, nbc_shape_numeric_fields) = {
        let mut numeric_inputs = shape_proven_ptr_locals.clone();
        for fact in numeric_inputs.values_mut() {
            let getters = crate::codegen::accessor_numeric::numeric_get_properties(fact, classes);
            // This temporary input describes property results, never raw slots.
            fact.numeric_fields.extend(getters);
        }
        numeric_inputs.extend(
            shape_lineage_locals
                .iter()
                .map(|(id, fact)| (*id, fact.clone())),
        );
        super::number_by_construction::shape_numeric_inputs(&numeric_inputs)
    };
    let number_by_construction_locals = super::collect_number_by_construction_locals(
        stmts,
        params,
        boxed_vars,
        module_globals,
        binding_types,
        spec_ta_lens,
        spec_ta_params,
        spec_numeric_params,
        &not_bigint_locals,
        module_global_proven_types,
        &nbc_shape_members,
        &nbc_shape_numeric_fields,
    );
    // A constructor argument that is never an Object is a LENGTH: the
    // buffer, typed-array and array-like forms of `new TA(x)` all need an
    // object. Numbers by construction, integer locals (an i32 proof, or
    // `undefined` before a scaffolding seed's first write, which is length 0)
    // and the specialized entry's proven numeric parameters qualify. A
    // parameter only while the body never rebinds it: the entry proved the
    // value it arrived with, not later writes.
    let rebound = super::spec_abi_sites::rebound_locals(stmts);
    let number_locals: HashSet<u32> = number_by_construction_locals
        .iter()
        .chain(
            spec_numeric_params
                .iter()
                .filter(|id| !rebound.contains(id)),
        )
        .copied()
        .collect();
    let non_object_locals: HashSet<u32> = number_locals.union(&integer_locals).copied().collect();
    let known_noalias_buffer_locals =
        collect_known_noalias_buffer_locals(stmts, &non_object_locals);
    let mut byte_aliases = Vec::new();
    super::ptr_shape_elements::walk_stmts(stmts, &mut |stmt| {
        if let Stmt::Let {
            id,
            init: Some(Expr::LocalGet(source)),
            ..
        } = stmt
        {
            byte_aliases.push((*id, *source));
        }
    });
    let interior_byte_locals = known_noalias_buffer_locals
        .iter()
        .copied()
        .filter(|id| {
            let mut names = HashSet::from([*id]);
            loop {
                let before = names.len();
                for &(alias, source) in &byte_aliases {
                    if names.contains(&source) {
                        names.insert(alias);
                    }
                }
                if names.len() == before {
                    break;
                }
            }
            names.iter().any(|name| {
                stmts.iter().any(|stmt| {
                    perry_hir::walker::stmt_any_expr(stmt, &mut |expr| {
                        directly_accesses_byte_local(expr, *name)
                    })
                })
            })
        })
        .collect();
    // The owned bindings no use can hand to code that reads their `.buffer`
    // (`collectors/sealed_buffers.rs`). Only these keep their construction
    // facts: observing `.buffer` rebinds a typed array to an external
    // backing, and `buffer.transfer()` then detaches it.
    let sealed_buffer_locals: HashSet<u32> = known_noalias_buffer_locals
        .iter()
        .copied()
        .filter(|id| module_dispatch.buffer_binding_is_sealed(*id))
        .collect();
    let late_exposed_buffer_locals: HashSet<u32> = known_noalias_buffer_locals
        .iter()
        .copied()
        .filter(|id| module_dispatch.buffer_binding_is_late_exposed(*id))
        .collect();
    let numeric_key_locals = super::numeric_key_locals::collect_numeric_key_locals(
        stmts,
        params,
        boxed_vars,
        module_globals,
        &non_object_locals,
        &known_noalias_buffer_locals,
    );
    let guarded_argument_route_locals = if module_dispatch.has_argument_shape_routes() {
        super::ptr_shape::collect_guarded_argument_route_locals(
            stmts,
            boxed_vars,
            module_globals,
            classes,
            module_dispatch,
            &not_bigint_locals,
            &element_shape_facts,
            spec_numeric_params,
        )
    } else {
        HashMap::new()
    };
    // Representation-selection Phase 4a.3: `Ptr<NumArray>` locals. Gated on
    // `PERRY_PTR_NUMARRAY_LOCALS`, the module-wide §5.2 barrier scan, and the
    // array-specific prototype-indexed-write kill inside the collector.
    let num_array_locals = super::ptr_numarray::collect_num_array_locals(
        stmts,
        boxed_vars,
        module_globals,
        module_dispatch,
        compile_time_constants,
        &integer_locals,
    );
    // i64-range integer-valued locals for the `%` fast path. Independent of
    // `integer_locals` (which is i32-RANGE and drives i32 shadow slots); this
    // one is consumed only by `type_analysis::numeric::integer_magnitude_bits`.
    let int_valued_i64_locals = super::int_valued_i64_locals::collect_int_valued_i64_locals(stmts);
    let graph = TypeFacts {
        representation: RepresentationFacts {
            integer_locals: integer_locals.clone(),
            int_valued_i64_locals,
            unsigned_i32_locals,
            not_bigint_locals,
            int_valued_ta_locals,
            loop_bounded_i32_locals,
            overflow_exit_counters,
            reassociable_f64_accumulators,
            loop_induction,
            number_by_construction_locals,
        },
        arrays: array_facts,
        effect: effect_facts,
        integer_range: IntegerRangeFacts {
            index_used_locals,
            strictly_i32_bounded_locals,
        },
        bounds: BoundsFacts {
            range_seed_locals: integer_locals,
        },
        alias_noalias: AliasNoAliasFacts {
            known_noalias_buffer_locals,
            interior_byte_locals,
            sealed_buffer_locals,
            late_exposed_buffer_locals,
            numeric_key_locals,
        },
        escape: EscapeFacts {
            non_escaping_news,
            non_escaping_new_used_fields,
            non_escaping_arrays,
            non_escaping_array_used_indices,
            non_escaping_array_length_only_indices,
            fusible_uppercase_locals,
            suffix_cursor_locals,
            non_escaping_object_literals,
            non_escaping_object_literal_used_fields,
            segment_for_of_sites,
            life_claims: std::sync::Arc::new(life_claims),
        },
        purity: PurityFacts {
            pure_helper_function_ids: clamp_fn_ids.clone(),
        },
        platform_constants: PlatformConstantFacts {
            constants: compile_time_constants.clone(),
        },
        shape_stability: ShapeStabilityFacts {
            scalar_replaceable_object_locals,
            shape_proven_ptr_locals,
            shape_lineage_locals,
            guarded_argument_route_locals,
            num_array_locals,
            exact_class_bindings: module_dispatch.new_bindings().clone(),
            ocreate_holder_bindings: module_dispatch.ocreate_bindings().clone(),
        },
        materialization_hazards,
    };
    debug_assert!(graph
        .range_seed_locals()
        .is_superset(graph.integer_locals()));
    debug_assert!(graph.arrays.length_stable_locals.iter().all(|id| {
        !graph.has_materialization_hazard(*id) && !graph.array_length_mutation_locals().contains(id)
    }));
    graph
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_native_region_fact_graph(
    stmts: &[Stmt],
    params: &[perry_hir::Param],
    flat_const_ids: &HashSet<u32>,
    clamp_fn_ids: &HashSet<u32>,
    arg_dependent_clamp_fn_ids: &HashSet<u32>,
    boxed_vars: &HashSet<u32>,
    module_globals: &HashMap<u32, String>,
    binding_types: &HashMap<u32, perry_hir::types::Type>,
    classes: &HashMap<String, &perry_hir::Class>,
    compile_time_constants: &HashMap<u32, f64>,
    module_dispatch: &super::ModuleDispatchFacts,
    module_global_proven_types: &HashMap<u32, perry_hir::types::Type>,
    proven_int32: &HashSet<u32>,
) -> NativeRegionFactGraph {
    collect_native_region_fact_graph_with_spec_params(
        stmts,
        params,
        flat_const_ids,
        clamp_fn_ids,
        arg_dependent_clamp_fn_ids,
        boxed_vars,
        module_globals,
        binding_types,
        classes,
        compile_time_constants,
        module_dispatch,
        &HashMap::new(),
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        module_global_proven_types,
        proven_int32,
    )
}

/// Variant carrying spec-ABI parameter facts (representation-selection Phase
/// 2): `TaPtr` lengths unlock in-bounds proofs, while raw-i32 params seed the
/// ordinary integer-local fixed point so derived index temps stay native.
#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_native_region_fact_graph_with_spec_params(
    stmts: &[Stmt],
    params: &[perry_hir::Param],
    flat_const_ids: &HashSet<u32>,
    clamp_fn_ids: &HashSet<u32>,
    arg_dependent_clamp_fn_ids: &HashSet<u32>,
    boxed_vars: &HashSet<u32>,
    module_globals: &HashMap<u32, String>,
    binding_types: &HashMap<u32, perry_hir::types::Type>,
    classes: &HashMap<String, &perry_hir::Class>,
    compile_time_constants: &HashMap<u32, f64>,
    module_dispatch: &super::ModuleDispatchFacts,
    spec_ta_lens: &HashMap<u32, i64>,
    spec_ta_params: &HashSet<u32>,
    spec_i32_params: &HashSet<u32>,
    spec_numeric_params: &HashSet<u32>,
    spec_number_array_params: &HashSet<u32>,
    module_global_proven_types: &HashMap<u32, perry_hir::types::Type>,
    proven_int32: &HashSet<u32>,
) -> NativeRegionFactGraph {
    collect_type_facts(
        stmts,
        params,
        flat_const_ids,
        clamp_fn_ids,
        arg_dependent_clamp_fn_ids,
        boxed_vars,
        module_globals,
        binding_types,
        classes,
        compile_time_constants,
        module_dispatch,
        spec_ta_lens,
        spec_ta_params,
        spec_i32_params,
        spec_numeric_params,
        spec_number_array_params,
        module_global_proven_types,
        proven_int32,
    )
}

// #854: thin wrapper over collect_type_facts, currently only exercised by this
// module's unit tests; kept as the focused-collector entry point.
#[cfg(test)]
pub(crate) fn collect_hir_facts(
    stmts: &[Stmt],
    flat_const_ids: &HashSet<u32>,
    clamp_fn_ids: &HashSet<u32>,
) -> TypeFacts {
    collect_type_facts(
        stmts,
        &[],
        flat_const_ids,
        clamp_fn_ids,
        &HashSet::new(),
        &HashSet::new(),
        &HashMap::new(),
        &HashMap::new(),
        &HashMap::new(),
        &HashMap::new(),
        // No class table here, so no scalar-method summary can apply; the
        // conservative default keeps it that way if one ever could.
        &super::ModuleDispatchFacts::default(),
        &HashMap::new(),
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        &HashMap::new(),
        &HashSet::new(),
    )
}

fn directly_accesses_byte_local(expr: &Expr, id: u32) -> bool {
    if matches!(expr, Expr::Closure { .. }) {
        return false;
    }
    let receiver = match expr {
        Expr::IndexGet { object, .. }
        | Expr::RegionOut { object, .. }
        | Expr::IndexSet { object, .. }
        | Expr::IndexUpdate { object, .. } => Some(object.as_ref()),
        Expr::Uint8ArrayGet { array, .. } | Expr::Uint8ArraySet { array, .. } => {
            Some(array.as_ref())
        }
        Expr::BufferIndexGet { buffer, .. } | Expr::BufferIndexSet { buffer, .. } => {
            Some(buffer.as_ref())
        }
        Expr::NativeMethodCall {
            module,
            method,
            object: Some(object),
            ..
        } if module == "buffer" && (method.starts_with("read") || method.starts_with("write")) => {
            Some(object.as_ref())
        }
        _ => None,
    };
    if matches!(receiver, Some(Expr::LocalGet(receiver)) if *receiver == id) {
        return true;
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        found |= directly_accesses_byte_local(child, id);
    });
    found
}

/// Immutable locals bound to a fresh, owned buffer or typed array.
///
/// `non_object_locals` are locals proven never to hold an Object at any read
/// (see the call site). A constructor argument built from them is a length,
/// so `new Int32Array(n)` owns fresh inline storage exactly as
/// `new Int32Array(8)` does. Unlike `known_length_locals` they are
/// whole-function facts, not scoped to a `let`, so a re-declaration never
/// removes them.
fn collect_known_noalias_buffer_locals(
    stmts: &[Stmt],
    non_object_locals: &HashSet<u32>,
) -> HashSet<u32> {
    let mut out = HashSet::new();
    let mut known_length_locals = HashSet::new();
    let lengths = LengthFacts { non_object_locals };
    collect_owned_buffer_lets(stmts, &mut out, &mut known_length_locals, &lengths);
    out
}

/// Whole-function facts consulted by the length predicates below.
struct LengthFacts<'a> {
    non_object_locals: &'a HashSet<u32>,
}

fn collect_owned_buffer_lets_child_scope(
    stmts: &[Stmt],
    out: &mut HashSet<u32>,
    known_length_locals: &HashSet<u32>,
    lengths: &LengthFacts<'_>,
) {
    let mut child_length_locals = known_length_locals.clone();
    collect_owned_buffer_lets(stmts, out, &mut child_length_locals, lengths);
}

fn collect_owned_buffer_lets(
    stmts: &[Stmt],
    out: &mut HashSet<u32>,
    known_length_locals: &mut HashSet<u32>,
    lengths: &LengthFacts<'_>,
) {
    for stmt in stmts {
        match stmt {
            Stmt::Let {
                id,
                mutable,
                init: Some(init),
                ..
            } => {
                if !*mutable && is_owned_u8_buffer_alloc(init, known_length_locals, lengths) {
                    out.insert(*id);
                }
                if !*mutable && is_fresh_uint8array_length_expr(init, known_length_locals, lengths)
                {
                    known_length_locals.insert(*id);
                } else {
                    known_length_locals.remove(id);
                }
            }
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                collect_owned_buffer_lets_child_scope(
                    then_branch,
                    out,
                    known_length_locals,
                    lengths,
                );
                if let Some(else_branch) = else_branch {
                    collect_owned_buffer_lets_child_scope(
                        else_branch,
                        out,
                        known_length_locals,
                        lengths,
                    );
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => {
                collect_owned_buffer_lets_child_scope(body, out, known_length_locals, lengths);
            }
            Stmt::For { init, body, .. } => {
                let mut loop_length_locals = known_length_locals.clone();
                if let Some(init) = init {
                    collect_owned_buffer_lets(
                        std::slice::from_ref(init.as_ref()),
                        out,
                        &mut loop_length_locals,
                        lengths,
                    );
                }
                collect_owned_buffer_lets(body, out, &mut loop_length_locals, lengths);
            }
            Stmt::Labeled { body, .. } => {
                collect_owned_buffer_lets_child_scope(
                    std::slice::from_ref(body.as_ref()),
                    out,
                    known_length_locals,
                    lengths,
                );
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                collect_owned_buffer_lets_child_scope(body, out, known_length_locals, lengths);
                if let Some(catch) = catch {
                    collect_owned_buffer_lets_child_scope(
                        &catch.body,
                        out,
                        known_length_locals,
                        lengths,
                    );
                }
                if let Some(finally) = finally {
                    collect_owned_buffer_lets_child_scope(
                        finally,
                        out,
                        known_length_locals,
                        lengths,
                    );
                }
            }
            Stmt::Switch { cases, .. } => {
                for case in cases {
                    collect_owned_buffer_lets_child_scope(
                        &case.body,
                        out,
                        known_length_locals,
                        lengths,
                    );
                }
            }
            Stmt::Let { init: None, .. }
            | Stmt::Expr(_)
            | Stmt::Return(_, _)
            | Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_)
            | Stmt::Throw(_)
            | Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_)
            | Stmt::ReleaseBoxes(_) => {}
        }
    }
}

fn is_owned_u8_buffer_alloc(
    expr: &Expr,
    known_length_locals: &HashSet<u32>,
    lengths: &LengthFacts<'_>,
) -> bool {
    match expr {
        Expr::BufferAlloc { .. } | Expr::BufferAllocUnsafe(_) => true,
        Expr::Uint8ArrayNew(None) => true,
        Expr::Uint8ArrayNew(Some(size)) => {
            is_fresh_uint8array_length_expr(size, known_length_locals, lengths)
        }
        Expr::TypedArrayNew { arg: None, .. } => true,
        Expr::TypedArrayNew {
            arg: Some(size), ..
        } => is_fresh_uint8array_length_expr(size, known_length_locals, lengths),
        Expr::NativeMethodCall {
            module,
            method,
            object: None,
            ..
        } if module == "buffer" && method == "copyBytesFrom" => true,
        Expr::NativeArenaView { .. } => true,
        _ => false,
    }
}

fn is_fresh_uint8array_length_expr(
    expr: &Expr,
    known_length_locals: &HashSet<u32>,
    lengths: &LengthFacts<'_>,
) -> bool {
    match expr {
        Expr::LocalGet(id) => {
            known_length_locals.contains(id) || lengths.non_object_locals.contains(id)
        }
        // `new Uint8Array(SIZE * SIZE)`, `new Float64Array(rows.length * 7)`:
        // the constructor's form depends only on whether its argument is an
        // Object, so any operator whose result is never one proves the length
        // form, whatever its operands are. This predicate asks only that, never
        // what the length is (`length_source_from_expr` resolves the value
        // later, with a `FnCtx` in hand, and records no constant length when
        // it cannot).
        //
        // Rejecting the product cost the whole buffer-view tier for the
        // receiver: no view means no inline element load, so every read paid a
        // `js_uint8array_index_get_value` call —
        // `benchmarks/suite/bench_int_arithmetic.ts` allocates exactly this way
        // and spent 54 calls per pixel because of it.
        e if super::spec_abi_sites::operator_result_is_never_object(e) => true,
        _ => is_fresh_uint8array_length_literal(expr),
    }
}

fn is_fresh_uint8array_length_literal(expr: &Expr) -> bool {
    match expr {
        Expr::Integer(n) => *n >= 0 && *n < i32::MAX as i64,
        Expr::Number(n) => n.is_finite() && n.fract() == 0.0 && *n >= 0.0 && *n < i32::MAX as f64,
        _ => false,
    }
}

fn collect_array_facts(
    stmts: &[Stmt],
    params: &[perry_hir::Param],
    module_globals: &HashMap<u32, String>,
    binding_types: &HashMap<u32, perry_hir::types::Type>,
) -> (ArrayFacts, EffectFacts, MaterializationHazardFacts) {
    let mut collector = ArrayFactCollector::default();
    collector.seed_params(params);
    collector.seed_module_bindings(module_globals, binding_types);
    collector.collect_stmts(stmts);
    collector.finish()
}

#[derive(Default)]
struct ArrayFactCollector {
    local_kinds: HashMap<u32, ArrayKindFact>,
    aliases: HashMap<u32, u32>,
    aliased_locals: HashSet<u32>,
    length_mutation_locals: HashSet<u32>,
    materialization_hazard_locals: HashSet<u32>,
    /// #6011/#6369: ids seeded purely from a *declared* `Packed*` array type —
    /// function params, and module-scope bindings read from an enclosing scope.
    /// Neither can be proven packed from this body alone (a param receives any
    /// array at runtime; a module global can be rewritten by another function),
    /// so these seeds are only versioning hints for the runtime-guard-validated
    /// packed loop matcher; body-observed mutations still downgrade them like
    /// any tracked local.
    declared_type_seeded_locals: HashSet<u32>,
    unknown_call_escape: bool,
    async_microtask_escape: bool,
}

impl ArrayFactCollector {
    /// #6011: seed `local_kinds` for function params whose *declared* type is
    /// a packed numeric array (e.g. `prices: number[]`). Only the numeric
    /// `Packed*` kinds are seeded — a `PackedValue`/`HoleyValue` param fact
    /// enables no consumer and would only widen the conservative-downgrade
    /// surface. Seeding happens before the body walk so every mutation the
    /// walk observes (push, aliasing, length writes, …) downgrades the param
    /// exactly like a `Stmt::Let`-declared array.
    fn seed_params(&mut self, params: &[perry_hir::Param]) {
        for param in params {
            if param.is_rest {
                continue;
            }
            self.seed_declared_array_type(param.id, &param.ty);
        }
    }

    /// #6369: same declared-type seed for a MODULE-SCOPE binding this body only
    /// *reads through* — `const prices: number[] = […]` at module scope, used
    /// inside a function or closure. Without it the binding has no array fact at
    /// all in this body, so the packed-numeric loop matchers reject it and a
    /// captured `number[]` is stuck one tier below the identical array passed as
    /// a parameter (which #6011 already seeds this exact way).
    ///
    /// Soundness is the same as the param seed's, and rests on the same two
    /// pillars: (1) the loop's entry guard
    /// (`js_typed_feedback_packed_*_loop_guard`) re-validates the *actual*
    /// runtime array — kind, packed-ness and the whole index window — and side
    /// exits to the generic loop when it does not hold, so a wrong seed costs a
    /// guard, never correctness; (2) the matched loop body is walked and admits
    /// only pure element reads/writes and scalar updates — no call, no `await`,
    /// no closure — so nothing reachable from the body can rebind the global or
    /// change the array's shape between the guard and the last iteration. Any
    /// mutation the body walk *does* see (push, alias, `length` write, identity
    /// escape) downgrades the seed exactly like a `Stmt::Let`-declared array.
    fn seed_module_bindings(
        &mut self,
        module_globals: &HashMap<u32, String>,
        binding_types: &HashMap<u32, perry_hir::types::Type>,
    ) {
        for id in module_globals.keys() {
            if let Some(ty) = binding_types.get(id) {
                self.seed_declared_array_type(*id, ty);
            }
        }
    }

    fn seed_declared_array_type(&mut self, id: u32, ty: &perry_hir::types::Type) {
        let kind = array_kind_from_declared_type(ty);
        if matches!(
            kind,
            ArrayKindFact::PackedI32 | ArrayKindFact::PackedU32 | ArrayKindFact::PackedF64
        ) {
            self.local_kinds.insert(id, kind);
            self.declared_type_seeded_locals.insert(id);
        }
    }

    fn collect_stmts(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            self.collect_stmt(stmt);
        }
    }

    fn collect_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Let { id, ty, init, .. } => {
                let declared_kind = array_kind_from_declared_type(ty);
                if declared_kind != ArrayKindFact::Unknown {
                    let combined_kind = init
                        .as_ref()
                        .map(|expr| array_kind_from_declared_initializer(declared_kind, expr))
                        .unwrap_or(ArrayKindFact::Unknown);
                    self.local_kinds.insert(*id, combined_kind);
                }
                if let Some(init) = init {
                    self.collect_expr(init);
                    self.record_local_alias_write(*id, init);
                } else {
                    self.aliases.remove(id);
                }
            }
            Stmt::Expr(expr) | Stmt::Return(Some(expr), _) | Stmt::Throw(expr) => {
                self.collect_expr(expr);
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.collect_expr(condition);
                self.collect_stmts(then_branch);
                if let Some(else_branch) = else_branch {
                    self.collect_stmts(else_branch);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                self.collect_expr(condition);
                self.collect_stmts(body);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(init) = init {
                    self.collect_stmt(init.as_ref());
                }
                if let Some(condition) = condition {
                    self.collect_expr(condition);
                }
                if let Some(update) = update {
                    self.collect_expr(update);
                }
                self.collect_stmts(body);
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                self.collect_stmts(body);
                if let Some(catch) = catch {
                    self.collect_stmts(&catch.body);
                }
                if let Some(finally) = finally {
                    self.collect_stmts(finally);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.collect_expr(discriminant);
                for case in cases {
                    if let Some(test) = &case.test {
                        self.collect_expr(test);
                    }
                    self.collect_stmts(&case.body);
                }
            }
            Stmt::Labeled { body, .. } => self.collect_stmt(body.as_ref()),
            Stmt::Return(None, _)
            | Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_)
            | Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_)
            | Stmt::ReleaseBoxes(_) => {}
        }
    }

    fn collect_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::ArrayPush {
                array_id, value, ..
            } => {
                let value_kind = if expr_is_i32_shaped(value) {
                    ArrayKindFact::PackedI32
                } else if expr_is_numeric_shaped(value) {
                    ArrayKindFact::PackedF64
                } else {
                    ArrayKindFact::PackedValue
                };
                self.mark_array_length_mutation(*array_id, value_kind);
                self.collect_expr(value);
            }
            Expr::ArrayPushSpread { array_id, source } => {
                self.mark_array_length_mutation(*array_id, ArrayKindFact::Unknown);
                self.collect_expr(source);
            }
            Expr::ArrayPop(id) | Expr::ArrayShift(id) => {
                self.mark_array_length_mutation(*id, ArrayKindFact::HoleyValue);
            }
            Expr::ArrayUnshift { array_id, value } => {
                self.mark_array_length_mutation(*array_id, ArrayKindFact::Unknown);
                self.collect_expr(value);
            }
            Expr::ArraySplice {
                array_id,
                start,
                delete_count,
                items,
            } => {
                self.mark_array_length_mutation(*array_id, ArrayKindFact::Unknown);
                self.collect_expr(start);
                if let Some(delete_count) = delete_count {
                    self.collect_expr(delete_count);
                }
                for item in items {
                    self.collect_expr(item);
                }
            }
            Expr::Array(elements, _) => {
                for element in elements {
                    self.mark_array_identity_exposure(element);
                    self.collect_expr(element);
                }
            }
            Expr::ArraySpread(elements) => {
                for element in elements {
                    match element {
                        ArrayElement::Expr(expr) => {
                            self.mark_array_identity_exposure(expr);
                            self.collect_expr(expr);
                        }
                        ArrayElement::Spread(expr) => {
                            self.collect_expr(expr);
                        }
                        ArrayElement::Hole => {}
                    }
                }
            }
            Expr::Object(fields) => {
                for (_, value) in fields {
                    self.mark_array_identity_exposure(value);
                    self.collect_expr(value);
                }
            }
            Expr::ObjectSpread { parts } => {
                for part in parts {
                    match part {
                        ObjectPart::Spread(value) => self.collect_expr(value),
                        ObjectPart::Define(_, value) => {
                            self.mark_array_identity_exposure(value);
                            self.collect_expr(value);
                        }
                        ObjectPart::Computed { key, value } => {
                            self.collect_expr(key);
                            self.mark_array_identity_exposure(value);
                            self.collect_expr(value);
                        }
                    }
                }
            }
            Expr::ArrayCopyWithin {
                array_id,
                target,
                start,
                end,
            } => {
                self.mark_array_materialization_hazard(*array_id);
                self.update_array_kind_for_local(*array_id, ArrayKindFact::Unknown);
                self.collect_expr(target);
                self.collect_expr(start);
                if let Some(end) = end {
                    self.collect_expr(end);
                }
            }
            Expr::IndexSet {
                object,
                index,
                value,
                ..
            } => {
                if let Expr::LocalGet(id) = object.as_ref() {
                    let value_kind = if expr_is_i32_shaped(value) {
                        ArrayKindFact::PackedI32
                    } else if expr_is_numeric_shaped(value) {
                        ArrayKindFact::PackedF64
                    } else {
                        ArrayKindFact::PackedValue
                    };
                    self.mark_array_length_mutation(*id, value_kind);
                }
                self.collect_expr(object);
                self.collect_expr(index);
                self.collect_expr(value);
            }
            Expr::IndexUpdate { object, index, .. } => {
                if let Expr::LocalGet(id) = object.as_ref() {
                    self.mark_array_length_mutation(*id, ArrayKindFact::Unknown);
                }
                self.collect_expr(object);
                self.collect_expr(index);
            }
            Expr::LocalSet(id, value) => {
                if self.tracked_array_root(*id).is_some() {
                    self.mark_array_materialization_hazard(*id);
                    self.update_array_kind_for_local(*id, ArrayKindFact::Unknown);
                }
                self.collect_expr(value);
                self.record_local_alias_write(*id, value);
            }
            Expr::PropertySet {
                object,
                property,
                value,
                ..
            } => {
                if let Expr::LocalGet(id) = object.as_ref() {
                    if property == "length" {
                        self.mark_array_length_mutation(*id, ArrayKindFact::Unknown);
                    } else {
                        self.mark_array_materialization_hazard(*id);
                    }
                }
                self.collect_expr(object);
                self.collect_expr(value);
            }
            Expr::PropertyUpdate { object, .. } => {
                if let Expr::LocalGet(id) = object.as_ref() {
                    self.mark_array_materialization_hazard(*id);
                }
                self.collect_expr(object);
            }
            Expr::ObjectFreeze(target)
            | Expr::ObjectSeal(target)
            | Expr::ObjectPreventExtensions(target) => {
                self.mark_array_target_materialization_hazard(target);
                self.collect_expr(target);
            }
            Expr::ObjectDefineProperty(target, key, descriptor)
            | Expr::ReflectDefineProperty {
                target,
                key,
                descriptor,
            } => {
                self.mark_array_target_materialization_hazard(target);
                self.collect_expr(target);
                self.collect_expr(key);
                self.collect_expr(descriptor);
            }
            Expr::ObjectDefineProperties(target, descriptors) => {
                self.mark_array_target_materialization_hazard(target);
                self.collect_expr(target);
                self.collect_expr(descriptors);
            }
            Expr::ObjectSetPrototypeOf(target, proto)
            | Expr::ReflectSetPrototypeOf { target, proto } => {
                self.mark_array_target_materialization_hazard(target);
                self.collect_expr(target);
                self.collect_expr(proto);
            }
            Expr::ObjectAssign { target, sources } => {
                self.mark_array_target_materialization_hazard(target);
                self.collect_expr(target);
                for source in sources {
                    self.collect_expr(source);
                }
            }
            Expr::ArraySort { array, comparator } => {
                self.mark_array_target_materialization_hazard(array);
                self.mark_unknown_call_escape();
                self.collect_expr(array);
                self.collect_expr(comparator);
            }
            Expr::ArrayForEach { array, callback }
            | Expr::ArrayMap { array, callback }
            | Expr::ArrayFilter { array, callback }
            | Expr::ArrayFind { array, callback }
            | Expr::ArrayFindIndex { array, callback }
            | Expr::ArrayFindLast { array, callback }
            | Expr::ArrayFindLastIndex { array, callback }
            | Expr::ArraySome { array, callback }
            | Expr::ArrayEvery { array, callback }
            | Expr::ArrayFlatMap { array, callback }
            | Expr::ArrayReduce {
                array,
                callback,
                initial: _,
            }
            | Expr::ArrayReduceRight {
                array,
                callback,
                initial: _,
            } => {
                self.mark_unknown_call_escape();
                self.collect_expr(array);
                self.collect_expr(callback);
                perry_hir::walker::walk_expr_children(expr, &mut |child| {
                    if !std::ptr::eq(child, array.as_ref())
                        && !std::ptr::eq(child, callback.as_ref())
                    {
                        self.collect_expr(child);
                    }
                });
            }
            Expr::ArrayReverseValue { receiver }
            | Expr::ArrayCopyWithinValue {
                receiver,
                target: _,
                start: _,
                end: _,
            } => {
                self.mark_array_target_materialization_hazard(receiver);
                perry_hir::walker::walk_expr_children(expr, &mut |child| {
                    self.collect_expr(child);
                });
            }
            Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
                self.mark_unknown_call_escape();
                self.collect_expr(callee);
                for arg in args {
                    self.collect_expr(arg);
                }
            }
            Expr::CallSpread { callee, args, .. } => {
                self.mark_unknown_call_escape();
                self.collect_expr(callee);
                for arg in args {
                    let inner = match arg {
                        perry_hir::CallArg::Expr(expr) | perry_hir::CallArg::Spread(expr) => expr,
                    };
                    self.collect_expr(inner);
                }
            }
            Expr::NativeMethodCall { object, args, .. } => {
                self.mark_unknown_call_escape();
                if let Some(object) = object {
                    self.collect_expr(object);
                }
                for arg in args {
                    self.collect_expr(arg);
                }
            }
            Expr::NewDynamic { callee, args, .. } => {
                self.mark_unknown_call_escape();
                self.collect_expr(callee);
                for arg in args {
                    self.collect_expr(arg);
                }
            }
            Expr::NewDynamicSpread { callee, args, .. } => {
                self.mark_unknown_call_escape();
                self.collect_expr(callee);
                for arg in args {
                    let inner = match arg {
                        perry_hir::CallArg::Expr(expr) | perry_hir::CallArg::Spread(expr) => expr,
                    };
                    self.collect_expr(inner);
                }
            }
            Expr::Await(operand, _)
            | Expr::Yield {
                value: Some(operand),
                ..
            }
            | Expr::QueueMicrotask(operand) => {
                self.mark_async_microtask_escape();
                self.collect_expr(operand);
            }
            Expr::Closure { .. } => {
                self.mark_unknown_call_escape();
                perry_hir::walker::walk_expr_children(expr, &mut |child| {
                    self.collect_expr(child);
                });
            }
            _ => {
                perry_hir::walker::walk_expr_children(expr, &mut |child| {
                    self.collect_expr(child);
                });
            }
        }
    }

    fn finish(mut self) -> (ArrayFacts, EffectFacts, MaterializationHazardFacts) {
        let aliases = self.aliases.clone();
        for (alias, root) in aliases {
            if self.materialization_hazard_locals.contains(&root)
                || self.materialization_hazard_locals.contains(&alias)
            {
                self.materialization_hazard_locals.insert(root);
                self.materialization_hazard_locals.insert(alias);
            }
            if self.length_mutation_locals.contains(&root)
                || self.length_mutation_locals.contains(&alias)
            {
                self.length_mutation_locals.insert(root);
                self.length_mutation_locals.insert(alias);
            }
            self.aliased_locals.insert(root);
            self.aliased_locals.insert(alias);
        }

        let length_stable_locals = self
            .local_kinds
            .keys()
            .copied()
            .filter(|id| {
                !self.length_mutation_locals.contains(id)
                    && !self.materialization_hazard_locals.contains(id)
            })
            .collect();
        let noalias_locals = self
            .local_kinds
            .keys()
            .copied()
            .filter(|id| !self.aliased_locals.contains(id))
            .collect();

        (
            ArrayFacts {
                local_kinds: self.local_kinds,
                length_stable_locals,
                noalias_locals,
                // Filled in by `collect_type_facts` — its own walk, with its
                // own admission terms, over the same statements.
                all_pointer_element_locals: HashSet::new(),
                // Filled in by `collect_type_facts` from the E1--E5 exact
                // element-shape proof.
                exact_element_classes: HashMap::new(),
                exact_numeric_element_fields: HashMap::new(),
            },
            EffectFacts {
                unknown_call_escape: self.unknown_call_escape,
                async_microtask_escape: self.async_microtask_escape,
                array_length_mutation_locals: self.length_mutation_locals,
            },
            MaterializationHazardFacts {
                initially_known_hazard_locals: self.materialization_hazard_locals,
            },
        )
    }

    fn record_local_alias_write(&mut self, target_id: u32, value: &Expr) {
        if let Expr::LocalGet(source_id) = value {
            let source_root = self.array_alias_root(*source_id);
            if self.local_kinds.contains_key(&source_root)
                || self.local_kinds.contains_key(&target_id)
            {
                if source_root != target_id {
                    self.aliases.insert(target_id, source_root);
                    self.aliased_locals.insert(source_root);
                    self.aliased_locals.insert(target_id);
                }
                return;
            }
        }
        self.aliases.remove(&target_id);
    }

    fn array_alias_root(&self, mut id: u32) -> u32 {
        let mut seen = HashSet::new();
        while let Some(next) = self.aliases.get(&id).copied() {
            if !seen.insert(id) {
                break;
            }
            id = next;
        }
        id
    }

    fn tracked_array_root(&self, id: u32) -> Option<u32> {
        let root = self.array_alias_root(id);
        if self.local_kinds.contains_key(&root) {
            Some(root)
        } else if self.local_kinds.contains_key(&id) {
            Some(id)
        } else {
            None
        }
    }

    fn mark_array_length_mutation(&mut self, id: u32, observed: ArrayKindFact) {
        if let Some(root) = self.tracked_array_root(id) {
            self.length_mutation_locals.insert(root);
            self.length_mutation_locals.insert(id);
            self.update_array_kind_for_local(root, observed);
            if id != root {
                self.update_array_kind_for_local(id, observed);
            }
        }
    }

    fn mark_array_materialization_hazard(&mut self, id: u32) {
        if let Some(root) = self.tracked_array_root(id) {
            self.materialization_hazard_locals.insert(root);
            self.materialization_hazard_locals.insert(id);
        }
    }

    fn mark_array_target_materialization_hazard(&mut self, target: &Expr) {
        if let Expr::LocalGet(id) = target {
            self.mark_array_materialization_hazard(*id);
            self.update_array_kind_for_local(*id, ArrayKindFact::Unknown);
        }
    }

    fn mark_array_identity_exposure(&mut self, expr: &Expr) {
        match expr {
            Expr::LocalGet(id) => {
                self.mark_array_materialization_hazard(*id);
            }
            Expr::LocalSet(_, value) => self.mark_array_identity_exposure(value),
            Expr::Sequence(exprs) => {
                if let Some(last) = exprs.last() {
                    self.mark_array_identity_exposure(last);
                }
            }
            Expr::Conditional {
                then_expr,
                else_expr,
                ..
            } => {
                self.mark_array_identity_exposure(then_expr);
                self.mark_array_identity_exposure(else_expr);
            }
            _ => {}
        }
    }

    fn mark_unknown_call_escape(&mut self) {
        self.unknown_call_escape = true;
        let ids: Vec<u32> = self.local_kinds.keys().copied().collect();
        for id in ids {
            // #6011: declared-type-seeded facts still lose their packed kind on
            // an unknown call (conservative for every fact consumer), but do NOT
            // gain a materialization hazard — params (and, #6369, module-scope
            // bindings) were never hazard-tracked before seeding existed, and
            // hazards feed non-fact consumers
            // (`array_length_receiver_is_loop_local`'s length-hoist gate) that
            // must not regress for `i < param.length` loops in call-bearing
            // bodies. Explicit hazards (freeze/defineProperty/identity escape
            // on the binding itself) still mark normally.
            if !self.declared_type_seeded_locals.contains(&id) {
                self.mark_array_materialization_hazard(id);
            }
            self.update_array_kind_for_local(id, ArrayKindFact::Unknown);
        }
    }

    fn mark_async_microtask_escape(&mut self) {
        self.async_microtask_escape = true;
        self.mark_unknown_call_escape();
    }

    fn update_array_kind_for_local(&mut self, id: u32, observed: ArrayKindFact) {
        if let Some(root) = self.tracked_array_root(id) {
            if let Some(kind) = self.local_kinds.get_mut(&root) {
                *kind = meet_array_kind(*kind, observed);
            }
        }
        if let Some(kind) = self.local_kinds.get_mut(&id) {
            *kind = meet_array_kind(*kind, observed);
        }
    }
}

fn array_kind_from_declared_type(ty: &perry_hir::types::Type) -> ArrayKindFact {
    match ty {
        perry_hir::types::Type::Array(elem)
            if matches!(elem.as_ref(), perry_hir::types::Type::Int32) =>
        {
            ArrayKindFact::PackedI32
        }
        perry_hir::types::Type::Array(elem) if matches!(elem.as_ref(), perry_hir::types::Type::Named(name) if name == "PerryU32") => {
            ArrayKindFact::PackedU32
        }
        perry_hir::types::Type::Array(elem)
            if matches!(elem.as_ref(), perry_hir::types::Type::Number) =>
        {
            ArrayKindFact::PackedF64
        }
        perry_hir::types::Type::Array(_) => ArrayKindFact::PackedValue,
        // #6011: `new Array<number>(n)` declares/infers as
        // `Generic { base: "Array", type_args: [Number] }` rather than
        // `Array(Number)` — classify the generic spelling identically.
        perry_hir::types::Type::Generic { base, type_args }
            if base == "Array" && type_args.len() == 1 =>
        {
            match &type_args[0] {
                perry_hir::types::Type::Int32 => ArrayKindFact::PackedI32,
                perry_hir::types::Type::Named(name) if name == "PerryU32" => {
                    ArrayKindFact::PackedU32
                }
                perry_hir::types::Type::Number => ArrayKindFact::PackedF64,
                _ => ArrayKindFact::PackedValue,
            }
        }
        perry_hir::types::Type::Generic { base, .. } if base == "Array" => {
            ArrayKindFact::PackedValue
        }
        _ => ArrayKindFact::Unknown,
    }
}

fn array_kind_from_initializer(expr: &Expr) -> ArrayKindFact {
    match expr {
        // #6011: `new Array()` / `new Array(n)` allocations. Zero args is an
        // empty array; one arg is (almost always) a length — all slots start
        // as TAG_HOLE, which the hole-tolerant packed-f64 range guard accepts.
        // A single NON-numeric arg (`new Array("x")`) actually stores the arg
        // at element 0, making the array non-numeric — that is still fine to
        // seed as PackedF64 because this fact is only a versioning hint: the
        // runtime guard revalidates every slot at loop entry and falls back
        // to the slow loop. Multiple args become elements, so they must all
        // be literal numbers for the packed-f64 seed.
        Expr::New {
            class_name, args, ..
        } if class_name == "Array" => {
            if args.len() <= 1 || args.iter().all(expr_is_literal_number) {
                ArrayKindFact::PackedF64
            } else {
                ArrayKindFact::PackedValue
            }
        }
        Expr::Array(elements, _) if elements.iter().all(expr_is_literal_i32) => {
            ArrayKindFact::PackedI32
        }
        Expr::Array(elements, _) if elements.iter().all(expr_is_literal_u32) => {
            ArrayKindFact::PackedU32
        }
        Expr::Array(elements, _) if elements.iter().all(expr_is_literal_number) => {
            ArrayKindFact::PackedF64
        }
        Expr::Array(_, _) => ArrayKindFact::PackedValue,
        Expr::ArraySpread(elements) => {
            let mut saw_hole = false;
            let mut all_numeric = true;
            for element in elements {
                match element {
                    perry_hir::ArrayElement::Expr(expr) => {
                        all_numeric &= expr_is_literal_number(expr);
                    }
                    perry_hir::ArrayElement::Spread(_) => return ArrayKindFact::Unknown,
                    perry_hir::ArrayElement::Hole => saw_hole = true,
                }
            }
            if saw_hole {
                ArrayKindFact::HoleyValue
            } else if elements.iter().all(|element| {
                matches!(
                    element,
                    perry_hir::ArrayElement::Expr(expr) if expr_is_literal_i32(expr)
                )
            }) {
                ArrayKindFact::PackedI32
            } else if elements.iter().all(|element| {
                matches!(
                    element,
                    perry_hir::ArrayElement::Expr(expr) if expr_is_literal_u32(expr)
                )
            }) {
                ArrayKindFact::PackedU32
            } else if all_numeric {
                ArrayKindFact::PackedF64
            } else {
                ArrayKindFact::PackedValue
            }
        }
        _ => ArrayKindFact::Unknown,
    }
}

fn array_kind_from_declared_initializer(declared: ArrayKindFact, init: &Expr) -> ArrayKindFact {
    if declared == ArrayKindFact::PackedU32 {
        return if initializer_is_literal_u32_array(init) {
            ArrayKindFact::PackedU32
        } else {
            match array_kind_from_initializer(init) {
                ArrayKindFact::Unknown => ArrayKindFact::Unknown,
                ArrayKindFact::PackedValue => ArrayKindFact::PackedValue,
                ArrayKindFact::HoleyValue => ArrayKindFact::HoleyValue,
                ArrayKindFact::PackedI32 | ArrayKindFact::PackedU32 | ArrayKindFact::PackedF64 => {
                    ArrayKindFact::PackedF64
                }
            }
        };
    }
    meet_declared_array_kind(declared, array_kind_from_initializer(init))
}

fn initializer_is_literal_u32_array(expr: &Expr) -> bool {
    match expr {
        Expr::Array(elements, _) => elements.iter().all(expr_is_literal_u32),
        Expr::ArraySpread(elements) => elements.iter().all(|element| {
            matches!(
                element,
                perry_hir::ArrayElement::Expr(expr) if expr_is_literal_u32(expr)
            )
        }),
        _ => false,
    }
}

fn expr_is_literal_number(expr: &Expr) -> bool {
    matches!(expr, Expr::Integer(_) | Expr::Number(_))
}

fn expr_is_literal_i32(expr: &Expr) -> bool {
    match expr {
        Expr::Integer(n) => i32::try_from(*n).is_ok(),
        Expr::Number(n) if n.is_finite() && n.fract() == 0.0 => {
            let value = *n as i64;
            i32::try_from(value).is_ok() && *n == value as f64
        }
        _ => false,
    }
}

fn expr_is_literal_u32(expr: &Expr) -> bool {
    match expr {
        Expr::Integer(n) => u32::try_from(*n).is_ok(),
        Expr::Number(n) if n.is_finite() && n.fract() == 0.0 => {
            let value = *n as i64;
            u32::try_from(value).is_ok() && *n == value as f64
        }
        _ => false,
    }
}

fn expr_is_i32_shaped(expr: &Expr) -> bool {
    match expr {
        Expr::Integer(n) => i32::try_from(*n).is_ok(),
        Expr::Binary {
            op, left, right, ..
        } if matches!(
            op,
            perry_hir::BinaryOp::BitAnd
                | perry_hir::BinaryOp::BitOr
                | perry_hir::BinaryOp::BitXor
                | perry_hir::BinaryOp::Shl
                | perry_hir::BinaryOp::Shr
                | perry_hir::BinaryOp::UShr
        ) =>
        {
            expr_is_numeric_shaped(left) && expr_is_numeric_shaped(right)
        }
        Expr::MathImul(left, right) => {
            expr_is_numeric_shaped(left) && expr_is_numeric_shaped(right)
        }
        _ => false,
    }
}

fn expr_is_numeric_shaped(expr: &Expr) -> bool {
    match expr {
        Expr::Integer(_)
        | Expr::Number(_)
        | Expr::LocalGet(_)
        | Expr::IndexGet { .. }
        | Expr::RegionOut { .. } => true,
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. } => {
            expr_is_numeric_shaped(left) && expr_is_numeric_shaped(right)
        }
        Expr::Unary { operand, .. } | Expr::NumberCoerce(operand) | Expr::Void(operand) => {
            expr_is_numeric_shaped(operand)
        }
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            expr_is_numeric_shaped(condition)
                && expr_is_numeric_shaped(then_expr)
                && expr_is_numeric_shaped(else_expr)
        }
        Expr::MathImul(left, right) | Expr::MathPow(left, right) => {
            expr_is_numeric_shaped(left) && expr_is_numeric_shaped(right)
        }
        Expr::MathMin(values) | Expr::MathMax(values) => values.iter().all(expr_is_numeric_shaped),
        Expr::MathAbs(value)
        | Expr::MathSqrt(value)
        | Expr::MathFloor(value)
        | Expr::MathCeil(value)
        | Expr::MathRound(value)
        | Expr::MathTrunc(value)
        | Expr::MathSign(value)
        | Expr::MathF16round(value) => expr_is_numeric_shaped(value),
        _ => false,
    }
}

fn meet_array_kind(left: ArrayKindFact, right: ArrayKindFact) -> ArrayKindFact {
    use ArrayKindFact::*;
    match (left, right) {
        (Unknown, _) | (_, Unknown) => Unknown,
        (HoleyValue, _) | (_, HoleyValue) => HoleyValue,
        (PackedValue, _) | (_, PackedValue) => PackedValue,
        (PackedI32, PackedI32) => PackedI32,
        (PackedU32, PackedU32) => PackedU32,
        (PackedI32, PackedF64) | (PackedF64, PackedI32) => PackedF64,
        (PackedU32, PackedF64) | (PackedF64, PackedU32) => PackedF64,
        (PackedI32, PackedU32) | (PackedU32, PackedI32) => PackedF64,
        (PackedF64, PackedF64) => PackedF64,
    }
}

fn meet_declared_array_kind(declared: ArrayKindFact, init: ArrayKindFact) -> ArrayKindFact {
    use ArrayKindFact::*;
    match (declared, init) {
        (PackedU32, PackedU32) => PackedU32,
        (PackedU32, PackedI32) => PackedF64,
        (PackedU32, PackedF64) => PackedF64,
        (PackedI32, PackedU32) => PackedF64,
        _ => meet_array_kind(declared, init),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_hir::types::Type;
    use perry_hir::BinaryOp;

    fn const_let(id: u32, init: Expr) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: format!("v{}", id),
            ty: Type::Named("Uint8Array".into()),
            mutable: false,
            init: Some(init),
        }
    }

    fn const_number_let(id: u32, init: Expr) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: format!("v{}", id),
            ty: Type::Number,
            mutable: false,
            init: Some(init),
        }
    }

    fn known_ids(stmts: Vec<Stmt>) -> HashSet<u32> {
        collect_known_noalias_buffer_locals(&stmts, &HashSet::new())
    }

    fn known_ids_with_non_objects(stmts: Vec<Stmt>, non_objects: &[u32]) -> HashSet<u32> {
        collect_known_noalias_buffer_locals(&stmts, &non_objects.iter().copied().collect())
    }

    fn mutable_number_let(id: u32, init: Expr) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: format!("v{}", id),
            ty: Type::Number,
            mutable: true,
            init: Some(init),
        }
    }

    fn number_array_let(id: u32, values: &[i64]) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: format!("a{}", id),
            ty: Type::Array(Box::new(Type::Number)),
            mutable: true,
            init: Some(Expr::Array(
                values.iter().copied().map(Expr::Integer).collect(),
                None,
            )),
        }
    }

    fn int32_array_let(id: u32, values: &[i64]) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: format!("a{}", id),
            ty: Type::Array(Box::new(Type::Int32)),
            mutable: true,
            init: Some(Expr::Array(
                values.iter().copied().map(Expr::Integer).collect(),
                None,
            )),
        }
    }

    fn u32_array_let(id: u32, values: &[i64]) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: format!("a{}", id),
            ty: Type::Array(Box::new(Type::Named("PerryU32".to_string()))),
            mutable: true,
            init: Some(Expr::Array(
                values.iter().copied().map(Expr::Integer).collect(),
                None,
            )),
        }
    }

    fn alias_let(id: u32, source_id: u32) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: format!("alias{}", id),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::LocalGet(source_id)),
        }
    }

    fn dynamic_call() -> Expr {
        Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::LocalGet(99)),
            args: Vec::new(),
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }
    }

    fn ushr0(left: Expr) -> Expr {
        Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::UShr,
            left: Box::new(left),
            right: Box::new(Expr::Integer(0)),
        }
    }

    #[test]
    fn uint8array_literal_lengths_are_known_noalias_sources() {
        let ids = known_ids(vec![
            const_let(1, Expr::Uint8ArrayNew(None)),
            const_let(2, Expr::Uint8ArrayNew(Some(Box::new(Expr::Integer(8))))),
            const_let(3, Expr::Uint8ArrayNew(Some(Box::new(Expr::Number(16.0))))),
        ]);

        assert!(ids.contains(&1));
        assert!(ids.contains(&2));
        assert!(ids.contains(&3));
    }

    #[test]
    fn uint8array_const_local_lengths_are_known_noalias_sources() {
        let ids = known_ids(vec![
            const_number_let(10, Expr::Integer(8)),
            const_let(1, Expr::Uint8ArrayNew(Some(Box::new(Expr::LocalGet(10))))),
            const_number_let(11, Expr::Number(16.0)),
            const_number_let(12, Expr::LocalGet(11)),
            const_let(2, Expr::Uint8ArrayNew(Some(Box::new(Expr::LocalGet(12))))),
        ]);

        assert!(ids.contains(&1));
        assert!(ids.contains(&2));
    }

    #[test]
    fn uint8array_non_literal_or_alias_possible_sources_are_not_noalias() {
        let ids = known_ids(vec![
            const_let(1, Expr::Uint8ArrayNew(Some(Box::new(Expr::LocalGet(99))))),
            const_let(2, Expr::Uint8ArrayNew(Some(Box::new(Expr::Integer(-1))))),
            const_let(3, Expr::Uint8ArrayNew(Some(Box::new(Expr::Number(3.5))))),
            const_let(4, Expr::Uint8ArrayNew(Some(Box::new(Expr::Number(-1.0))))),
            const_let(
                5,
                Expr::Uint8ArrayNew(Some(Box::new(Expr::Number(i32::MAX as f64)))),
            ),
            mutable_number_let(6, Expr::Integer(8)),
            const_let(7, Expr::Uint8ArrayNew(Some(Box::new(Expr::LocalGet(6))))),
        ]);

        assert!(ids.is_empty(), "unexpected noalias ids: {ids:?}");
    }

    fn int32_new(arg: Expr) -> Expr {
        Expr::TypedArrayNew {
            kind: perry_hir::TYPED_ARRAY_KIND_INT32,
            arg: Some(Box::new(arg)),
        }
    }

    #[test]
    fn typed_array_of_a_non_object_local_owns_its_storage() {
        // `new Int32Array(n)` with `n` proven never an Object (a Number, an
        // integer local) is the LENGTH form, including through arithmetic.
        let ids = known_ids_with_non_objects(
            vec![
                const_let(1, int32_new(Expr::LocalGet(50))),
                const_let(
                    2,
                    int32_new(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::Sub,
                        left: Box::new(Expr::LocalGet(50)),
                        right: Box::new(Expr::Integer(1)),
                    }),
                ),
            ],
            &[50],
        );
        assert!(ids.contains(&1) && ids.contains(&2), "{ids:?}");
    }

    #[test]
    fn typed_array_of_a_computed_length_owns_its_storage_whatever_the_operands() {
        // #11810: `new Int32Array(rows.length * 7)`, `-x`, `a < b`, `typeof x`
        // with `rows`/`x` (local 99) of unknown provenance. Each operator's
        // result is never an Object, so each is the LENGTH form. The bare
        // property read and the bare unknown local stay unowned.
        let rows_length = || Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::LocalGet(99)),
            property: "length".to_string(),
            byte_offset: 0,
        };
        let ids = known_ids(vec![
            const_let(
                1,
                int32_new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Mul,
                    left: Box::new(rows_length()),
                    right: Box::new(Expr::Integer(7)),
                }),
            ),
            const_let(
                2,
                int32_new(Expr::Unary {
                    op: perry_hir::UnaryOp::Neg,
                    operand: Box::new(Expr::LocalGet(99)),
                }),
            ),
            const_let(
                3,
                int32_new(Expr::Compare {
                    byte_offset: 0,
                    op: perry_hir::CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(99)),
                    right: Box::new(rows_length()),
                }),
            ),
            const_let(4, int32_new(Expr::TypeOf(Box::new(Expr::LocalGet(99))))),
            const_let(5, int32_new(rows_length())),
            const_let(6, int32_new(Expr::LocalGet(99))),
        ]);
        for id in [1, 2, 3, 4] {
            assert!(ids.contains(&id), "local {id} not owned: {ids:?}");
        }
        for id in [5, 6] {
            assert!(!ids.contains(&id), "local {id} wrongly owned: {ids:?}");
        }
    }

    /// `collect_type_facts` for one function whose parameter 1 is a
    /// specialized entry's proven Number.
    /// Module-wide dispatch facts for a module whose init is `stmts`: an owned
    /// buffer binding must also be sealed (`collectors/sealed_buffers.rs`), and
    /// the fail-safe default seals nothing.
    fn sealed_dispatch(stmts: &[Stmt]) -> crate::collectors::ModuleDispatchFacts {
        let mut m = perry_hir::Module::new("hir_facts_test");
        m.init = stmts.to_vec();
        crate::collectors::collect_module_dispatch_facts(&m)
    }

    fn facts_with_spec_numeric_param(stmts: &[Stmt]) -> TypeFacts {
        let params = vec![perry_hir::Param {
            byte_offset: 0,
            id: 1,
            name: "n".into(),
            ty: Type::Number,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            arguments_object: None,
        }];
        collect_type_facts(
            stmts,
            &params,
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &sealed_dispatch(stmts),
            &HashMap::new(),
            &HashSet::new(),
            &HashSet::new(),
            &[1].into_iter().collect(),
            &HashSet::new(),
            &HashMap::new(),
            &HashSet::new(),
        )
    }

    #[test]
    fn a_rebound_specialized_numeric_parameter_is_not_a_length() {
        // The entry proved the Number the parameter ARRIVED with. A `var n`
        // re-declaration reuses the parameter's id and may bind a buffer, so
        // `new Int32Array(n)` is then the view form, not owned storage; with
        // no rebinding it is the length form.
        let owned = |rebind: bool| {
            let mut stmts = Vec::new();
            if rebind {
                stmts.push(Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 1,
                    name: "n".into(),
                    ty: Type::Number,
                    mutable: true,
                    init: Some(Expr::LocalGet(99)),
                });
            }
            stmts.push(const_let(2, int32_new(Expr::LocalGet(1))));
            facts_with_spec_numeric_param(&stmts)
                .known_noalias_buffer_locals()
                .contains(&2)
        };
        assert!(owned(false), "an untouched numeric parameter is a length");
        assert!(!owned(true), "a re-declared parameter is not a length");
    }

    #[test]
    fn typed_array_of_a_buffer_array_like_or_typed_array_is_never_owned_by_length() {
        // 60 = new Uint8Array(16), 61 = [1, 2], 62 = new Int32Array(4), 99 an
        // unknown (buffer-valued) local: each is an Object, so
        // `new Int32Array(x)` is the view / copy form. None is a non-Object
        // local, and a `const` binding of one is not a length local either,
        // whatever its declared type says.
        let ids = known_ids_with_non_objects(
            vec![
                const_number_let(60, Expr::Uint8ArrayNew(Some(Box::new(Expr::Integer(16))))),
                const_number_let(
                    61,
                    Expr::Array(vec![Expr::Integer(1), Expr::Integer(2)], None),
                ),
                const_let(62, int32_new(Expr::Integer(4))),
                const_let(1, int32_new(Expr::LocalGet(60))),
                const_let(2, int32_new(Expr::LocalGet(61))),
                const_let(3, int32_new(Expr::LocalGet(62))),
                const_let(4, int32_new(Expr::LocalGet(99))),
            ],
            &[50],
        );
        assert!(ids.contains(&62), "{ids:?}");
        for id in [1, 2, 3, 4] {
            assert!(!ids.contains(&id), "local {id} wrongly owned: {ids:?}");
        }
    }

    #[test]
    fn mutable_ushr_zero_recurrence_is_unsigned_i32_not_signed_integer() {
        let facts = collect_hir_facts(
            &[
                const_let(1, ushr0(Expr::Integer(0x9E3779B9))),
                mutable_number_let(2, ushr0(Expr::LocalGet(1))),
                Stmt::Expr(Expr::LocalSet(
                    2,
                    Box::new(ushr0(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::BitXor,
                        left: Box::new(Expr::LocalGet(2)),
                        right: Box::new(Expr::Integer(0x1234)),
                    })),
                )),
            ],
            &HashSet::new(),
            &HashSet::new(),
        );

        assert!(facts.unsigned_i32_locals().contains(&2));
        assert!(facts.proves_unsigned_i32_lowering(2));
        assert!(!facts.integer_locals().contains(&2));
    }

    #[test]
    fn signed_write_disqualifies_unsigned_i32_local() {
        let facts = collect_hir_facts(
            &[
                mutable_number_let(2, ushr0(Expr::Integer(0x9E3779B9))),
                Stmt::Expr(Expr::LocalSet(
                    2,
                    Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::BitOr,
                        left: Box::new(Expr::LocalGet(2)),
                        right: Box::new(Expr::Integer(0)),
                    }),
                )),
            ],
            &HashSet::new(),
            &HashSet::new(),
        );

        assert!(!facts.unsigned_i32_locals().contains(&2));
    }

    #[test]
    fn bounded_modulo_accumulator_seeds_integer_provenance() {
        // The pre-#7123 integer collector deliberately rejects bare `%`.
        // Once trip-count x magnitude proves the whole accumulator range, that
        // stronger fact must reach the ordinary integer-storage gate too.
        let stmts = vec![
            mutable_number_let(1, Expr::Integer(0)),
            Stmt::For {
                init: Some(Box::new(mutable_number_let(2, Expr::Integer(0)))),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: perry_hir::CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(2)),
                    right: Box::new(Expr::Integer(1000)),
                }),
                update: Some(Expr::Update {
                    id: 2,
                    op: perry_hir::UpdateOp::Increment,
                    prefix: false,
                }),
                body: vec![Stmt::Expr(Expr::LocalSet(
                    1,
                    Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::Add,
                        left: Box::new(Expr::LocalGet(1)),
                        right: Box::new(Expr::Binary {
                            byte_offset: 0,
                            op: BinaryOp::Mod,
                            left: Box::new(Expr::LocalGet(2)),
                            right: Box::new(Expr::Integer(10)),
                        }),
                    }),
                ))],
            },
        ];
        let facts = collect_hir_facts(&stmts, &HashSet::new(), &HashSet::new());

        assert!(facts.loop_bounded_i32_locals().contains(&1));
        assert!(facts.integer_locals().contains(&1));
    }

    #[test]
    fn native_fact_graph_collects_platform_purity_and_noalias_subgraphs() {
        let mut constants = HashMap::new();
        constants.insert(90, 1.0);
        let mut pure_helpers = HashSet::new();
        pure_helpers.insert(7);

        let graph = collect_native_region_fact_graph(
            &[const_let(
                1,
                Expr::Uint8ArrayNew(Some(Box::new(Expr::Integer(8)))),
            )],
            &[],
            &HashSet::new(),
            &pure_helpers,
            &HashSet::new(),
            &HashSet::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &constants,
            &sealed_dispatch(&[const_let(
                1,
                Expr::Uint8ArrayNew(Some(Box::new(Expr::Integer(8)))),
            )]),
            &HashMap::new(),
            &HashSet::new(),
        );

        assert!(graph.known_noalias_buffer_locals().contains(&1));
        assert!(graph.proves_noalias_buffer(1));
        assert_eq!(graph.compile_time_constants().get(&90), Some(&1.0));
        assert_eq!(graph.platform_constant(90), Some(1.0));
        assert!(graph.purity.pure_helper_function_ids.contains(&7));
        assert!(graph.proves_pure_helper(7));
    }

    #[test]
    fn packed_i32_array_fact_requires_int32_array_with_i32_literal_initializer() {
        let facts = collect_hir_facts(
            &[
                int32_array_let(1, &[1, 2, 3]),
                number_array_let(2, &[1, 2, 3]),
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 3,
                    name: "fractional".to_string(),
                    ty: Type::Array(Box::new(Type::Int32)),
                    mutable: true,
                    init: Some(Expr::Array(vec![Expr::Number(1.5)], None)),
                },
            ],
            &HashSet::new(),
            &HashSet::new(),
        );

        assert_eq!(facts.array_kind(1), ArrayKindFact::PackedI32);
        assert!(facts.proves_packed_i32_array(1));
        assert_eq!(facts.array_kind(2), ArrayKindFact::PackedF64);
        assert!(!facts.proves_packed_i32_array(2));
        assert_eq!(facts.array_kind(3), ArrayKindFact::PackedF64);
        assert!(!facts.proves_packed_i32_array(3));
    }

    #[test]
    fn packed_u32_array_fact_requires_perry_u32_array_with_u32_literal_initializer() {
        let facts = collect_hir_facts(
            &[
                u32_array_let(1, &[0, 4_000_000_000]),
                int32_array_let(2, &[0, 1]),
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 3,
                    name: "negative".to_string(),
                    ty: Type::Array(Box::new(Type::Named("PerryU32".to_string()))),
                    mutable: true,
                    init: Some(Expr::Array(vec![Expr::Integer(-1)], None)),
                },
            ],
            &HashSet::new(),
            &HashSet::new(),
        );

        assert_eq!(facts.array_kind(1), ArrayKindFact::PackedU32);
        assert!(facts.proves_packed_u32_array(1));
        assert_eq!(facts.array_kind(2), ArrayKindFact::PackedI32);
        assert!(!facts.proves_packed_u32_array(2));
        assert_eq!(facts.array_kind(3), ArrayKindFact::PackedF64);
        assert!(!facts.proves_packed_u32_array(3));
    }

    #[test]
    fn native_fact_graph_collects_range_and_shape_escape_facts() {
        let stmts = vec![
            mutable_number_let(1, Expr::Integer(0)),
            Stmt::Expr(Expr::index_get_at(
                Box::new(Expr::LocalGet(2)),
                Box::new(Expr::LocalGet(1)),
                0,
            )),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "o".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Object(vec![("x".to_string(), Expr::Integer(1))])),
            },
        ];

        let graph = collect_native_region_fact_graph(
            &stmts,
            &[],
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &crate::collectors::ModuleDispatchFacts::default(),
            &HashMap::new(),
            &HashSet::new(),
        );

        assert!(graph.integer_locals().contains(&1));
        assert!(graph.proves_i32_lowering(1));
        assert!(graph.proves_bounds_range_seed(1));
        assert!(graph.index_used_locals().contains(&1));
        assert!(graph.non_escaping_object_literals().contains_key(&3));
        assert!(graph
            .shape_stability
            .scalar_replaceable_object_locals
            .contains(&3));
        assert!(graph.scalar_replaceable_object_locals().contains(&3));
        assert!(graph.proves_scalar_replacement(3));
        assert!(!graph.has_materialization_hazard(3));
    }

    #[test]
    fn numeric_array_literal_gets_noalias_length_stable_packed_f64_proof() {
        let graph = collect_hir_facts(
            &[number_array_let(1, &[1, 2, 3])],
            &HashSet::new(),
            &HashSet::new(),
        );

        assert_eq!(graph.array_kind(1), ArrayKindFact::PackedF64);
        assert!(graph.proves_noalias_array(1));
        assert!(graph.proves_array_length_stable(1));
        assert!(!graph.has_materialization_hazard(1));
        assert!(graph.proves_packed_f64_array(1));
    }

    #[test]
    fn array_alias_and_grow_mutation_invalidate_packed_f64_proof() {
        let graph = collect_hir_facts(
            &[
                number_array_let(1, &[1, 2, 3]),
                alias_let(2, 1),
                Stmt::Expr(Expr::ArrayPush {
                    array_id: 2,
                    value: Box::new(Expr::Integer(4)),
                    field_writeback: None,
                }),
            ],
            &HashSet::new(),
            &HashSet::new(),
        );

        assert!(graph.array_length_mutation_locals().contains(&1));
        assert!(!graph.has_materialization_hazard(1));
        assert!(!graph.proves_noalias_array(1));
        assert!(!graph.proves_array_length_stable(1));
        assert!(!graph.proves_packed_f64_array(1));
    }

    #[test]
    fn non_mutating_array_alias_drops_noalias_but_not_length_stability() {
        let graph = collect_hir_facts(
            &[number_array_let(1, &[1, 2, 3]), alias_let(2, 1)],
            &HashSet::new(),
            &HashSet::new(),
        );

        assert_eq!(graph.array_kind(1), ArrayKindFact::PackedF64);
        assert!(!graph.proves_noalias_array(1));
        assert!(graph.proves_array_length_stable(1));
        assert!(!graph.has_materialization_hazard(1));
        assert!(!graph.proves_packed_f64_array(1));
    }

    #[test]
    fn alias_index_set_invalidates_root_array_length_stability() {
        let graph = collect_hir_facts(
            &[
                number_array_let(1, &[1, 2, 3]),
                alias_let(2, 1),
                Stmt::Expr(Expr::index_set_at(
                    Box::new(Expr::LocalGet(2)),
                    Box::new(Expr::Integer(0)),
                    Box::new(Expr::Integer(9)),
                    0,
                )),
            ],
            &HashSet::new(),
            &HashSet::new(),
        );

        assert!(graph.array_length_mutation_locals().contains(&1));
        assert!(graph.array_length_mutation_locals().contains(&2));
        assert!(!graph.proves_array_length_stable(1));
        assert!(!graph.has_materialization_hazard(1));
        assert!(!graph.proves_packed_f64_array(1));
    }

    #[test]
    fn direct_array_index_set_invalidates_length_stability_not_materialization() {
        let graph = collect_hir_facts(
            &[
                number_array_let(1, &[1, 2, 3]),
                Stmt::Expr(Expr::index_set_at(
                    Box::new(Expr::LocalGet(1)),
                    Box::new(Expr::Integer(0)),
                    Box::new(Expr::Integer(9)),
                    0,
                )),
            ],
            &HashSet::new(),
            &HashSet::new(),
        );

        assert!(graph.array_length_mutation_locals().contains(&1));
        assert!(!graph.proves_array_length_stable(1));
        assert!(!graph.has_materialization_hazard(1));
        assert!(!graph.proves_packed_f64_array(1));
    }

    #[test]
    fn aggregate_array_identity_exposure_marks_materialization_hazard() {
        let graph = collect_hir_facts(
            &[
                number_array_let(1, &[1, 2, 3]),
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 2,
                    name: "box".to_string(),
                    ty: Type::Array(Box::new(Type::Array(Box::new(Type::Number)))),
                    mutable: false,
                    init: Some(Expr::Array(vec![Expr::LocalGet(1)], None)),
                },
            ],
            &HashSet::new(),
            &HashSet::new(),
        );

        assert!(graph.has_materialization_hazard(1));
        assert!(!graph.proves_array_length_stable(1));
        assert!(!graph.proves_packed_f64_array(1));
    }

    #[test]
    fn unknown_call_escape_marks_array_materialization_hazard() {
        let graph = collect_hir_facts(
            &[number_array_let(1, &[1, 2, 3]), Stmt::Expr(dynamic_call())],
            &HashSet::new(),
            &HashSet::new(),
        );

        assert!(graph.has_unknown_call_escape());
        assert!(graph.has_materialization_hazard(1));
        assert!(!graph.proves_array_length_stable(1));
        assert!(!graph.proves_packed_f64_array(1));
    }

    #[test]
    fn async_microtask_escape_is_tracked_as_effect_fact() {
        let graph = collect_hir_facts(
            &[
                number_array_let(1, &[1, 2, 3]),
                Stmt::Expr(Expr::Await(Box::new(Expr::Undefined), 0)),
            ],
            &HashSet::new(),
            &HashSet::new(),
        );

        assert!(graph.has_async_microtask_escape());
        assert!(graph.has_unknown_call_escape());
        assert!(graph.has_materialization_hazard(1));
        assert!(!graph.proves_array_length_stable(1));
        assert!(!graph.proves_packed_f64_array(1));
    }

    // Regression: a mutable `let __d = undefined` seed (the shape the
    // iterator-protocol array-destructuring lowering emits for each binding
    // element) must NOT leak integer-ness into its immutable `const` copy
    // chain. `cbBase = __d` then `cb = cbBase` previously ended up in
    // `integer_locals` + `strictly_i32_bounded_locals`, giving `cb` an i32
    // shadow slot that fptosi'd a NaN-boxed object/string to i32::MIN
    // (`(number).setName is not a function` in drizzle's column builders).
    #[test]
    fn destructure_undefined_seed_does_not_leak_into_const_copy_chain() {
        // let __d = undefined        (id 1, mutable seed)
        // if (cond) { __d = undefined } else { __d = src.value }  (non-int writes)
        // const cbBase = __d         (id 2)
        // const cb = cbBase          (id 3)
        let stmts = vec![
            mutable_number_let(1, Expr::Undefined),
            Stmt::If {
                condition: Expr::LocalGet(98),
                then_branch: vec![Stmt::Expr(Expr::LocalSet(1, Box::new(Expr::Undefined)))],
                else_branch: Some(vec![Stmt::Expr(Expr::LocalSet(
                    1,
                    Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(Expr::LocalGet(99)),
                        property: "value".to_string(),
                    }),
                ))]),
            },
            const_let(2, Expr::LocalGet(1)),
            const_let(3, Expr::LocalGet(2)),
        ];

        let ints = super::super::integer_locals::collect_integer_locals(
            &stmts,
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
        );

        assert!(
            !ints.contains(&1),
            "mutable undefined seed must be disqualified"
        );
        assert!(
            !ints.contains(&2),
            "const copy of a disqualified seed must not be integer"
        );
        assert!(
            !ints.contains(&3),
            "second-hop const copy must not be integer (the regressing slot)"
        );
    }

    // Guard against over-pruning: a `const` whose source is a *legitimately*
    // integer mutable accumulator (every write `| 0`) must stay in the set so
    // image_convolution-style i32 chains keep their shadow slots.
    #[test]
    fn const_copy_of_live_integer_accumulator_stays_integer() {
        let bitor0 = |left: Expr| Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::BitOr,
            left: Box::new(left),
            right: Box::new(Expr::Integer(0)),
        };
        // let acc = 0|0 ; acc = (acc) | 0 ; const snap = acc;
        let stmts = vec![
            mutable_number_let(1, bitor0(Expr::Integer(0))),
            Stmt::Expr(Expr::LocalSet(1, Box::new(bitor0(Expr::LocalGet(1))))),
            const_let(2, Expr::LocalGet(1)),
        ];

        let ints = super::super::integer_locals::collect_integer_locals(
            &stmts,
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
        );

        assert!(ints.contains(&1), "live |0 accumulator must stay integer");
        assert!(
            ints.contains(&2),
            "const copy of a live integer accumulator must stay integer"
        );
    }

    // Regression (parameter-destructuring path): the bindings the *param*
    // destructure lowering emits are `mutable: true` with no reassignment, so
    // they escape an immutable-only re-validation. They must still be pruned
    // via their init-only definition when their `undefined`-seed source is
    // disqualified.
    #[test]
    fn destructure_mutable_param_bindings_do_not_leak_into_copy() {
        // let __d = undefined           (id 1, mutable seed, has non-int writes)
        // __d = src.value
        // let cbBase = __d              (id 2, mutable binding, NO LocalSet)
        // const cb = cbBase             (id 3)
        let stmts = vec![
            mutable_number_let(1, Expr::Undefined),
            Stmt::Expr(Expr::LocalSet(
                1,
                Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(Expr::LocalGet(99)),
                    property: "value".to_string(),
                }),
            )),
            mutable_number_let(2, Expr::LocalGet(1)),
            const_let(3, Expr::LocalGet(2)),
        ];

        let ints = super::super::integer_locals::collect_integer_locals(
            &stmts,
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
        );

        assert!(
            !ints.contains(&1),
            "mutable undefined seed must be disqualified"
        );
        assert!(
            !ints.contains(&2),
            "mutable param binding copied from a disqualified seed must not be integer"
        );
        assert!(
            !ints.contains(&3),
            "const copy of the mutable param binding must not be integer"
        );
    }

    // Provenance hole #1 (the clamp_fn_ids bypass): a local admitted via a
    // clamp3-shaped call must be pruned when an *argument* of that call is
    // disqualified — clamp3 returns one of its arguments verbatim, so the
    // result is only an integer if the arguments are. Previously
    // `is_int32_producing_expr` accepted any clamp call unconditionally, so
    // the candidate kept its i32 slot forever.
    #[test]
    fn clamp_admitted_local_is_pruned_when_arg_source_is_disqualified() {
        let clamp_call = |arg: Expr| Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(7)),
            args: vec![arg, Expr::Integer(0), Expr::Integer(100)],
            type_args: vec![],
            byte_offset: 0,
            callee_text: None,
        };
        // let src = undefined; src = obj.value;       (disqualified seed)
        // const xx = clamp3(src, 0, 100);             (clamp-admitted)
        // const yy = xx;                              (downstream copy)
        let stmts = vec![
            mutable_number_let(1, Expr::Undefined),
            Stmt::Expr(Expr::LocalSet(
                1,
                Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(Expr::LocalGet(99)),
                    property: "value".to_string(),
                }),
            )),
            const_let(2, clamp_call(Expr::LocalGet(1))),
            const_let(3, Expr::LocalGet(2)),
        ];
        let clamp_ids: HashSet<u32> = [7].into_iter().collect();

        let ints = super::super::integer_locals::collect_integer_locals(
            &stmts,
            &HashSet::new(),
            &clamp_ids,
            &clamp_ids,
            &HashSet::new(),
        );
        assert!(!ints.contains(&1), "non-int-written seed must be pruned");
        assert!(
            !ints.contains(&2),
            "clamp3-admitted local must follow its disqualified argument"
        );
        assert!(
            !ints.contains(&3),
            "copy of the clamp3-admitted local must be pruned transitively"
        );

        // Same shape with integer-stable arguments keeps the optimization.
        let ok_stmts = vec![
            mutable_number_let(1, Expr::Integer(5)),
            const_let(2, clamp_call(Expr::LocalGet(1))),
            const_let(3, Expr::LocalGet(2)),
        ];
        let ints = super::super::integer_locals::collect_integer_locals(
            &ok_stmts,
            &HashSet::new(),
            &clamp_ids,
            &clamp_ids,
            &HashSet::new(),
        );
        assert!(ints.contains(&2), "int-arg clamp3 result must stay integer");
        assert!(ints.contains(&3), "copy of live clamp3 result must stay");

        // Argument-INdependent clamp functions (clampU8 / returns_integer —
        // they coerce internally) must keep admitting double-valued args.
        let coercing_stmts = vec![const_let(2, clamp_call(Expr::LocalGet(98)))];
        let ints = super::super::integer_locals::collect_integer_locals(
            &coercing_stmts,
            &HashSet::new(),
            &clamp_ids,
            &HashSet::new(),
            &HashSet::new(),
        );
        assert!(
            ints.contains(&2),
            "internally-coercing clamp result must stay integer regardless of args"
        );
    }

    // Provenance hole #2 (init bypass on written locals): a candidate WITH
    // `LocalSet` writes was never re-validated through its init, so
    // `let b = a; …use b…; b = 1` kept b integer after `a` was disqualified
    // — reads between the init and the int write saw a truncated pointer.
    #[test]
    fn written_local_is_still_revalidated_through_its_init() {
        // let a = undefined; a = obj.value;   (disqualified seed)
        // let b = a;                          (init copies disqualified a)
        // b = 1;                              (later int write)
        let stmts = vec![
            mutable_number_let(1, Expr::Undefined),
            Stmt::Expr(Expr::LocalSet(
                1,
                Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(Expr::LocalGet(99)),
                    property: "value".to_string(),
                }),
            )),
            mutable_number_let(2, Expr::LocalGet(1)),
            Stmt::Expr(Expr::LocalSet(2, Box::new(Expr::Integer(1)))),
        ];

        let ints = super::super::integer_locals::collect_integer_locals(
            &stmts,
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
        );
        assert!(
            !ints.contains(&2),
            "a written local whose init copies a disqualified source must be pruned"
        );
    }

    // Provenance hole #3 (Update bypass): `const y = x++` was unconditionally
    // int-producing even when `x` never was (or stopped being) an integer.
    #[test]
    fn update_admitted_local_follows_its_target() {
        // let x = undefined; x = obj.value; const y = x++;
        let stmts = vec![
            mutable_number_let(1, Expr::Undefined),
            Stmt::Expr(Expr::LocalSet(
                1,
                Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(Expr::LocalGet(99)),
                    property: "value".to_string(),
                }),
            )),
            const_let(
                2,
                Expr::Update {
                    id: 1,
                    op: perry_hir::UpdateOp::Increment,
                    prefix: false,
                },
            ),
        ];

        let ints = super::super::integer_locals::collect_integer_locals(
            &stmts,
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
            &HashSet::new(),
        );
        assert!(
            !ints.contains(&2),
            "`x++` over a disqualified local must not stay integer"
        );
    }

    /// #10418: `&` `|` `^` `<<` `>>` over two operands that may be BigInts
    /// compute a BigInt, so their result must not make a local integer-valued
    /// — the int32 slot read `const x = a & b` back as `0`. A literal operand,
    /// a proven-Number local or an integer candidate (here a raw-i32 spec
    /// parameter) still proves the Number result.
    #[test]
    fn bigint_capable_bitwise_init_is_not_an_integer_local() {
        let any_param = |id: u32| perry_hir::Param {
            byte_offset: 0,
            id,
            name: format!("p{id}"),
            ty: Type::Any,
            default: None,
            decorators: vec![],
            is_rest: false,
            arguments_object: None,
        };
        let any_const = |id: u32, init: Expr| Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: format!("v{id}"),
            ty: Type::Any,
            mutable: false,
            init: Some(init),
        };
        let bin = |op: BinaryOp, left: Expr, right: Expr| Expr::Binary {
            byte_offset: 0,
            op,
            left: Box::new(left),
            right: Box::new(right),
        };
        const A: u32 = 10;
        const B: u32 = 11;
        let params = [any_param(A), any_param(B)];
        let stmts = vec![
            // const x = a & b;
            any_const(
                1,
                bin(BinaryOp::BitAnd, Expr::LocalGet(A), Expr::LocalGet(B)),
            ),
            // const y = a & 255;
            any_const(
                2,
                bin(BinaryOp::BitAnd, Expr::LocalGet(A), Expr::Integer(255)),
            ),
            // const z = b << y;
            any_const(3, bin(BinaryOp::Shl, Expr::LocalGet(B), Expr::LocalGet(2))),
            // const w = x ^ b;
            any_const(
                4,
                bin(BinaryOp::BitXor, Expr::LocalGet(1), Expr::LocalGet(B)),
            ),
        ];
        let not_bigint = super::super::not_bigint_locals::NotBigIntFacts::collect(
            &stmts,
            &params,
            &HashMap::new(),
        );
        let empty = HashSet::new();
        let ints = super::super::integer_locals::collect_integer_locals_with_seeds(
            &stmts,
            &empty,
            &empty,
            &empty,
            &empty,
            &empty,
            &not_bigint,
        );
        assert!(!ints.contains(&1), "`a & b` may be a BigInt: {ints:?}");
        assert!(ints.contains(&2), "`a & 255` is a Number: {ints:?}");
        assert!(
            ints.contains(&3),
            "`b << y` has a proven-Number operand: {ints:?}"
        );
        assert!(!ints.contains(&4), "`x ^ b` may be a BigInt: {ints:?}");

        // A raw-i32 spec parameter is an integer candidate, so it proves the
        // Number result of every bitwise operator it is an operand of.
        let seeds: HashSet<u32> = [A].into_iter().collect();
        let ints = super::super::integer_locals::collect_integer_locals_with_seeds(
            &stmts,
            &empty,
            &empty,
            &empty,
            &empty,
            &seeds,
            &not_bigint,
        );
        assert!(ints.contains(&1), "an i32 operand proves `a & b`: {ints:?}");
        assert!(ints.contains(&4), "`x ^ b` inherits `x`'s proof: {ints:?}");
    }
}
