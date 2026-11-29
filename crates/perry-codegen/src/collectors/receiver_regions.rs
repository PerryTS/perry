//! Receiver regions — one vocabulary for "receiver R has fact F, valid until
//! boundary B" (#9254).
//!
//! # Why this exists
//!
//! Phase 1 found sixteen separate receiver-keyed fact mechanisms on `FnCtx`;
//! P8 removed the class-field-loop twin, leaving fifteen in the active inventory.
//! The original issue singled out six (`cached_lengths`,
//! `bounded_index_pairs`, `packed_f64_loop_facts`,
//! `masked_window_array_facts`, `buffer_view_slots`, and the
//! `packed_receiver_*` trio); Phase 4 has now moved all six into this table.
//! The expanded audit also records `int_range_facts`,
//! `bounded_buffer_index_pairs`, `guarded_buffer_index_pairs`,
//! `element_shape_loop_facts`,
//! `versioned_indexed_loop_facts`, `stable_packed_loop_facts`,
//! `string_window_array_facts`, `buffer_data_slots`, and `class_keys_slots`.
//! Historically, each answered the same two questions
//! — *what do we know about this receiver* and *how long may we believe it* —
//! and each answers the second question in a different, hand-rolled way:
//!
//! | mechanism | tables |
//! |---|---|
//! | `retain(|f| f.scope_id != id)` at scope exit | `receiver_descriptors[bounded_index]` / `[packed_f64_loop]` / `[masked_window_array]` (formerly three independent tables) |
//! | insert/remove pair with no id | `receiver_descriptors[cached_length]` and the base address payload (formerly `cached_lengths` and `packed_receiver_*`) |
//! | mutable field downgraded in place, never removed | `receiver_descriptors[buffer_view]` (formerly `buffer_view_slots`) |
//! | reloaded at the safepoint instead of invalidated | base address payload (formerly `packed_receiver_*`) |
//!
//! and a fifth boundary — the **unwind edge** — is expressed by none of them.
//! It is honoured today only indirectly: the packed matcher rejects
//! `Stmt::Try` outright (`stmt/loops.rs`), masked-window regions consult
//! `ctx.try_depth` before privatising, and `flush_packed_accumulator_locals`
//! writes loop-carried accumulators back at the throw site (#9185/#9210).
//! Every one of those is a local decision by one tier. A tier added tomorrow
//! inherits none of them.
//!
//! # What this module is
//!
//! The model plus the active descriptor table. Phase 1 added the boundary
//! vocabulary and equivalence lint without changing lowering. Phase 2 routes
//! the packed/versioned clone's receiver hoist through
//! [`ReceiverDescriptorTable`]: the table owns the rooted box, pre-masked base
//! handle and poll refresh recipe as one entry, and asks [`boundary_admits`]
//! before carrying that address across a back-edge poll. Phase 3 lets ordinary
//! counted loops attach a conditional plain/numeric-array validation to the
//! same entry, but only after this module proves the loop region contains no
//! ender other than the poll covered by that refresh recipe. Phase 4 folds the
//! five remaining mechanisms named by the proposal into this table: cached
//! lengths, bounded indices, packed and masked representations, and
//! non-moving buffer views.
//!
//! The precedent is `TypeFacts::purity` / `TypeFacts::shape_stability`
//! (`collectors/hir_facts.rs`, #854): a subgraph the collector populates and
//! no pass yet consumes.
//!
//! # The conservative direction
//!
//! A region is a run of code across which no object can be *relocated*. The
//! safe error is to report **too many** enders: more enders means shorter
//! regions means fewer facts believed for less time. That is the same bias
//! `collectors::safepoint_sites` takes for a different consumer ("an
//! over-approximation biased toward spilling"), and the same one-sided
//! contract `loop_purity::loop_may_allocate` states for itself — `false` must
//! mean *provably* cannot allocate. `region_enders_in_stmts` is asserted equal
//! to `loop_may_allocate` on a shared battery in the phase-1 tests, which is
//! what keeps this file honest: the model is checked against a shipping,
//! audited predicate rather than against its own restatement.

// `ReceiverDescriptorTable`, the poll boundary algebra and region formation
// are production consumers; the inventory/lint helpers are `cfg(test)`.

use crate::expr::{MaskedWindowArrayFact, PackedF64LoopFact};
#[cfg(test)]
use crate::loop_purity;
use crate::native_value::BufferViewSlot;
use perry_hir::{CompareOp, Expr, Stmt, UnaryOp};

/// Why a no-relocation region ends.
///
/// Derived from the collection points codegen actually has. Ordering is by
/// how hard the ender is to see in source, not by severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RegionEnder {
    /// A call whose direct callee is not on the audited non-collecting
    /// allowlist (`gc_call_effects::classify_direct_callee` → `Unknown`), a
    /// call to a module function not proven leaf by the transitive closure, or
    /// any indirect call. The overwhelming majority of enders.
    CollectingCall,
    /// An allocating literal, property store or index store: these lower to a
    /// runtime helper that allocates and can collect. Separate from
    /// `CollectingCall` because they carry no callee name in source and are
    /// the ones #8583 found invisible.
    AllocatingOperation,
    /// A coercing operator over an operand not proven a non-pointer primitive.
    /// `ToPrimitive` dispatches to a user `valueOf` / `Symbol.toPrimitive` /
    /// `toString`, which is arbitrary JS: it allocates, and it collects.
    Coercion,
    /// `await`, `yield`, or an async-first call: control reaches the microtask
    /// pump, whose outermost boundary runs the moving minor collection.
    Suspension,
    /// A `throw`, or the unwind successor of an `invoke`. The throw helpers
    /// allocate the Error they raise, so the handler's roots are relocated —
    /// and, unlike every other ender, this one leaves the *fall-through* path
    /// untouched, which is why a tier can be accidentally correct on it for
    /// years (#9185).
    UnwindEdge,
    /// A loop back-edge GC poll. Deliberately placed, and the only collection
    /// point inside an otherwise call-free fast clone.
    BackEdgePoll,
    /// The collecting call on the miss arm of a descriptor read
    /// (`expr::index_get::descriptor_read`): the exact generic `Get`, which
    /// may run a getter (arbitrary JS: it allocates, moves, writes any
    /// binding or array, and may throw). The lowering emits the cold-arm
    /// refresh of every active descriptor right after its normal return
    /// (`ReceiverDescriptorTable::cold_arm_refreshes`).
    ColdArmCall,
    /// An expression this model does not classify. Reported as an ender
    /// because the default must be "assume it collects": the allowlist below
    /// is what has been argued sound, and everything else — a closure
    /// allocation, a template literal, a spread, a regex, a `PropertyGet` that
    /// may reach a getter — has not been.
    Unmodelled,
}

impl RegionEnder {
    /// Whether the ender can relocate objects *without* transferring control
    /// out of the region's fall-through path.
    ///
    /// `UnwindEdge` is the one that cannot: it diverts. A fact consulted only
    /// on the fall-through path is unaffected by it, which is exactly why
    /// unwind safety is so easy to get accidentally right — and why a fact
    /// that is *written back* at region exit (a loop-carried accumulator) is
    /// not, because the unwind edge skips that exit block.
    #[cfg(test)]
    pub(crate) fn is_fallthrough(self) -> bool {
        !matches!(self, RegionEnder::UnwindEdge)
    }

    /// Whether the ender may also leave the region by a throw. A cold-arm
    /// call is both a fall-through relocation and an implicit unwind edge
    /// (its getter can throw), so a fact written back at region exit must
    /// refuse it.
    #[cfg(test)]
    pub(crate) fn may_unwind(self) -> bool {
        !matches!(self, RegionEnder::BackEdgePoll)
    }
}

/// How a fact table expresses the extent of its claim.
///
/// One variant per mechanism found in the fifteen tables. These are
/// descriptions of what is implemented today, not a proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FactBoundary {
    /// `retain(|f| f.scope_id != id)` at the exit of the scope that pushed it.
    ScopeId,
    /// An insert/remove (or push/pop) pair around one lowering call, with no
    /// identifier — validity is the dynamic extent of that call.
    DynamicExtent,
    /// Never removed. A mutable field on the entry is downgraded at each
    /// hazard instead (`AliasState::MayAlias`,
    /// `BufferViewPointerState::Invalidated`).
    InPlaceDegradation,
    /// Reloaded from the authoritative root at the safepoint, rather than
    /// invalidated. `receiver_descriptors` is the first consumer.
    PollRefresh,
    /// `PollRefresh`, and re-derived on the cold arm of a descriptor read
    /// too: after the cold call returns, the box is reloaded from its
    /// binding, re-rooted and re-validated, and the handle re-derived
    /// (`ReceiverDescriptorTable::cold_arm_refreshes`).
    ColdArmRefresh,
    /// Nothing removes or downgrades it.
    #[allow(dead_code)]
    // claim kind of the receiver-region model (#9254); no table constructs it
    Never,
}

/// What a table claims about a receiver. The axis that matters for boundary
/// checking is whether the claim names an *address*.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReceiverClaim {
    /// A `length` value, an index range, or any other arithmetic relation. A
    /// moving collection changes an object's address, never its length, so
    /// these survive relocation by content.
    ScalarRelation,
    /// The receiver's element representation (packed raw f64, dense i32, a
    /// proven element shape). Survives relocation — it is a property of the
    /// object, not of where it lives — but dies at anything that can *mutate*
    /// the receiver, which is a strictly larger set than the enders here.
    Representation,
    /// A cached raw pointer, box, or masked handle. Relocation invalidates it
    /// outright; this is the only claim for which a region boundary is
    /// load-bearing rather than incidental.
    Address,
    /// A raw address into storage whose allocation is explicitly non-moving.
    /// Collection and unwind do not stale it; receiver reassignment, backing
    /// replacement, disposal and alias escape are handled by descriptor-table
    /// degradation APIs instead.
    NonMovingAddress,
}

/// One table's claim about one receiver, in the shared vocabulary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReceiverDescriptor {
    /// The fact table this descriptor was normalised from, for diagnostics.
    pub(crate) table: &'static str,
    /// The receiver's `LocalId`.
    pub(crate) receiver: u32,
    pub(crate) claim: ReceiverClaim,
    pub(crate) boundary: FactBoundary,
    /// Whether the tier that owns this table structurally excludes `Stmt::Try`
    /// from the region it forms (the packed matcher does; a buffer-view
    /// descriptor has no region at all).
    pub(crate) excludes_try: bool,
}

/// Why a descriptor's declared boundary does not cover an ender present in its
/// region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BoundaryViolation {
    pub(crate) table: &'static str,
    pub(crate) receiver: u32,
    pub(crate) ender: RegionEnder,
    pub(crate) why: &'static str,
}

/// The core rule: may `desc` still be believed across `ender`?
///
/// Read this as the one place the boundary algebra lives. Every tier
/// implements some projection of it by hand today.
pub(crate) fn boundary_admits(
    desc: &ReceiverDescriptor,
    ender: RegionEnder,
) -> Result<(), BoundaryViolation> {
    let deny = |why| {
        Err(BoundaryViolation {
            table: desc.table,
            receiver: desc.receiver,
            ender,
            why,
        })
    };

    match desc.claim {
        // A length or an index range is a value: relocation does not touch
        // it, but mutation does. A cold-arm call runs user code that can
        // shorten an array, detach or resize a buffer: no scalar is believed
        // across it. (Today no region admits a scalar claim together with any
        // other user-code ender.)
        ReceiverClaim::ScalarRelation | ReceiverClaim::NonMovingAddress => match ender {
            RegionEnder::ColdArmCall => {
                deny("user code on a cold arm can change a length, an index bound or a backing")
            }
            _ => Ok(()),
        },

        // A representation claim survives relocation but not arbitrary user
        // code, which can convert the receiver's storage out from under it.
        ReceiverClaim::Representation => match ender {
            RegionEnder::BackEdgePoll => Ok(()),
            // Re-validated on the cold arm itself.
            RegionEnder::ColdArmCall if desc.boundary == FactBoundary::ColdArmRefresh => Ok(()),
            RegionEnder::ColdArmCall => {
                deny("representation claim is not re-validated after the cold arm's user code")
            }
            RegionEnder::CollectingCall
            | RegionEnder::AllocatingOperation
            | RegionEnder::Coercion
            | RegionEnder::Suspension
            | RegionEnder::Unmodelled => {
                deny("user code reachable from this ender can change the receiver's storage kind")
            }
            RegionEnder::UnwindEdge => {
                if desc.excludes_try {
                    Ok(())
                } else {
                    deny("representation claim may be consulted in a handler the tier never gated")
                }
            }
        },

        // An address dies at every relocation, with exactly one exception.
        ReceiverClaim::Address => match (ender, desc.boundary) {
            // The poll is the one ender a refresh recipe is written for; a
            // cold-arm descriptor's recipe covers the poll as well.
            (
                RegionEnder::BackEdgePoll,
                FactBoundary::PollRefresh | FactBoundary::ColdArmRefresh,
            ) => Ok(()),
            (RegionEnder::ColdArmCall, FactBoundary::ColdArmRefresh) => Ok(()),
            (RegionEnder::ColdArmCall, _) => {
                deny("cached address is not reloaded after the cold arm that may have moved or replaced it")
            }
            (RegionEnder::BackEdgePoll, _) => {
                deny("cached address is not reloaded at the back-edge poll that may have moved it")
            }
            // The unwind edge diverts, so a read-only cache consulted only on
            // the fall-through path is unharmed — but only if the tier
            // actually excluded `Try` from its region.
            (RegionEnder::UnwindEdge, _) if desc.excludes_try => Ok(()),
            (RegionEnder::UnwindEdge, _) => deny(
                "cached address may be consulted in a handler reached after a relocating throw",
            ),
            _ => deny("cached address does not survive this relocation point"),
        },
    }
}

/// The concrete refresh recipe carried by a materialised address descriptor.
///
/// The box slot is a precise frame root, so evacuation rewrites it directly.
/// `source_root` remains the authoritative binding used by #9111's poll-arm
/// reload, and `base_handle_slot` caches `box & POINTER_MASK` for packed lanes.
/// Keeping the three names in one value prevents the parallel-map drift this
/// module was introduced to remove.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReceiverPollRefresh {
    pub(crate) rooted_box_slot: String,
    pub(crate) base_handle_slot: String,
    pub(crate) source_root: String,
}

/// Strength of the one-time array validation attached by an ordinary counted
/// loop. Numeric validation includes every plain-array invariant and also
/// proves raw-f64 element representation, so it may serve a plain read too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReceiverArrayValidationKind {
    Plain,
    Numeric,
}

/// Descriptor data consumed at an ordinary bounded array read.
///
/// `valid_i1` is loop-invariant. When false the read takes its established
/// guarded fallback and never consumes `base_handle_slot`; when true the
/// region contract guarantees the cached handle remains usable until the next
/// poll refresh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReceiverArrayAccess {
    pub(crate) valid_i1: String,
    pub(crate) base_handle_slot: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ActiveArrayValidation {
    contract: ReceiverDescriptor,
    kind: ReceiverArrayValidationKind,
    /// Phase 3: a loop-invariant SSA `i1`. A cold-arm entry: an `i1` slot
    /// the cold-arm refresh re-validates into (`cold_arm`).
    valid_i1: String,
    /// The trusted descriptor reads of a cold-arm entry (`Expr` addresses
    /// the region classified through `descriptor_read_route`); `None` for
    /// phase 3.
    cold_arm: Option<Vec<usize>>,
}

/// A cold-arm descriptor's data at a descriptor read
/// (`expr::index_get::descriptor_read`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ColdArmArrayAccess {
    /// `i1` slot: the receiver passed the validation since the last refresh.
    pub(crate) valid_slot: String,
    pub(crate) base_handle_slot: String,
    pub(crate) kind: ReceiverArrayValidationKind,
}

/// What one active cold-arm entry re-derives after a cold call returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ColdArmRefreshRecipe {
    pub(crate) refresh: ReceiverPollRefresh,
    pub(crate) valid_slot: String,
    pub(crate) kind: ReceiverArrayValidationKind,
}

#[derive(Debug, Clone)]
struct ActiveReceiverDescriptor {
    contract: ReceiverDescriptor,
    data: ActiveReceiverData,
}

#[derive(Debug, Clone)]
enum ActiveReceiverData {
    Address {
        refresh: ReceiverPollRefresh,
        array_validation: Option<ActiveArrayValidation>,
    },
    CachedLength {
        slot: String,
    },
    BoundedIndex {
        index_local_id: u32,
        scope_id: u32,
    },
    PackedF64Loop(PackedF64LoopFact),
    MaskedWindowArray(MaskedWindowArrayFact),
    BufferView(BufferViewSlot),
    /// PR-D (DESIGN-p4l1 §4.3): the element base of `this.<field>` held
    /// across a loop (`stmt::field_base`).
    FieldBase(FieldBase),
}

/// The element base of the Array in `this.<field>`, held across a loop
/// whose only region ender is its back-edge poll (`stmt::field_base`).
///
/// `base_slot` is an `i64` slot holding the live (never forwarded) head's
/// handle; element `i` is at `base + 24 + 8 * i`. It is an address, so it
/// is believed only under the poll's refresh recipe: the poll block, and
/// the cold arm of a read that may collect, reload `read` from `this`'s
/// root, resolve forwarding and store the head again.
#[derive(Debug, Clone)]
pub(crate) struct FieldBase {
    pub(crate) field: String,
    /// The field read the install and every refresh lower: `this.<field>`
    /// as the field read call's own read writes it.
    pub(crate) read: Expr,
    pub(crate) rep: crate::codegen::FactsArrRep,
    pub(crate) base_slot: String,
}

/// Active materialised receiver descriptors for one function lowering.
///
/// A hoisted byte-cell access proof for one local and one brand set. It holds
/// the rooted receiver it was resolved for and is revalidated at its next
/// use when that receiver differs or when an executed call dirtied it (the
/// call-emission choke point in `LlBlock`). Buffer-family cells and their
/// native backing are non-moving, so a clean proof's data and length stay
/// exact until a call can detach, resize or rebind the owner.
#[derive(Clone, Debug)]
pub(crate) struct ByteViewParamAccess {
    pub valid_i1: String,
    pub data_i64: String,
    pub receiver_root_slot: String,
    pub owner_root_slot: String,
    /// The owner's untagged address, written with `data_slot` and read only
    /// while the proof is clean: a call dirties the proof, so like the data
    /// address it never outlives a collection.
    pub owner_raw_slot: String,
    pub data_slot: String,
    pub length_slot: String,
    /// `i8` proof state: 0 = dirty (every executed call stores it), 1 = valid,
    /// 2 = resolved but not admitted (the runtime arm serves it).
    pub valid_slot: String,
    /// A parameter or immutable lexical binding. Each declaration dirties
    /// its proof, so there is no receiver change while the proof is clean.
    pub fixed_receiver: bool,
    pub brands: Vec<u8>,
}

/// Entries are kept in installation order so refresh IR is deterministic.
/// Nested packed clones reuse an outer entry for the same receiver; a scope
/// removes only the entries it installed itself.
#[derive(Debug, Default)]
pub(crate) struct ReceiverDescriptorTable {
    byte_view_params: std::collections::HashMap<(u32, Vec<u8>), ByteViewParamAccess>,
    retained_byte_owners: Vec<(String, String)>,
    entries: Vec<ActiveReceiverDescriptor>,
    /// 5L (step5 DESIGN §4.1): the scoped Number-local sets, innermost last.
    /// Each is the set a guarded clone proved for its own body: the locals
    /// its entry test admitted and whose every in-clone write is
    /// Number-preserving. The function scope is the static
    /// `number_by_construction_locals`; `type_analysis::local_is_number` is
    /// the one query over both. A scope ends with `dematerialize_scope`, like
    /// every other scoped payload here, so the slow clone and post-loop code
    /// never see it.
    number_locals: Vec<(u32, Vec<u32>)>,
    // Scalar SSA captures, owned by the same guarded proof scope. No runtime state.
    numeric_callbacks: Vec<(u32, u32, crate::stmt::numeric_callbacks::Admission)>,
    raw_callback_locals: Vec<(u32, Vec<u32>)>,
    /// b2: descriptor reads being lowered by their slow arm (the ordinary
    /// route), by `Expr` address; innermost last.
    cold_arm_bypass: Vec<usize>,
}

impl ReceiverDescriptorTable {
    /// Lower the descriptor read at `index_get` by the ordinary route (its
    /// slow arm) until the matching `pop_cold_arm_bypass`.
    pub(crate) fn push_cold_arm_bypass(&mut self, index_get: usize) {
        self.cold_arm_bypass.push(index_get);
    }

    pub(crate) fn pop_cold_arm_bypass(&mut self, index_get: usize) {
        assert_eq!(self.cold_arm_bypass.pop(), Some(index_get));
    }

    pub(crate) fn cold_arm_bypassed(&self, index_get: usize) -> bool {
        self.cold_arm_bypass.contains(&index_get)
    }

    pub(crate) fn materialize_raw_callback_locals(&mut self, scope: u32, locals: Vec<u32>) {
        self.raw_callback_locals.push((scope, locals));
    }
    pub(crate) fn callback_local_is_raw_f64(&self, local: u32) -> bool {
        self.raw_callback_locals
            .iter()
            .any(|(_, ids)| ids.contains(&local))
    }

    pub(crate) fn materialize_numeric_callback(
        &mut self,
        scope: u32,
        local: u32,
        admission: crate::stmt::numeric_callbacks::Admission,
    ) {
        self.numeric_callbacks.push((scope, local, admission));
    }

    pub(crate) fn numeric_callback(
        &self,
        local: u32,
    ) -> Option<&crate::stmt::numeric_callbacks::Admission> {
        self.numeric_callbacks
            .iter()
            .rev()
            .find(|(_, id, _)| *id == local)
            .map(|(_, _, a)| a)
    }

    pub(crate) fn retain_byte_owner(&mut self, receiver: String, owner: String) {
        self.retained_byte_owners.push((receiver, owner));
    }

    pub(crate) fn materialize_byte_view_param(
        &mut self,
        receiver: u32,
        access: ByteViewParamAccess,
    ) {
        self.byte_view_params
            .insert((receiver, access.brands.clone()), access);
    }

    /// A lexical binding creates a new receiver even when its initializer
    /// is a pure read. Reuse the proof's existing dirty state; an immutable
    /// binding then needs no identity comparison until its next declaration.
    pub(crate) fn byte_receiver_binding(&mut self, receiver: u32, immutable: bool) -> Vec<String> {
        self.byte_view_params
            .iter_mut()
            .filter(|((id, _), _)| *id == receiver)
            .map(|(_, access)| {
                access.fixed_receiver = immutable;
                access.valid_slot.clone()
            })
            .collect()
    }

    /// The proof installed for `receiver` with exactly `brands`.
    pub(crate) fn byte_view_access(
        &self,
        receiver: u32,
        brands: &[u8],
    ) -> Option<&ByteViewParamAccess> {
        self.byte_view_params.get(&(receiver, brands.to_vec()))
    }

    /// A proof installed for `receiver` under any brand set (lowest first).
    pub(crate) fn byte_view_param(&self, receiver: u32) -> Option<&ByteViewParamAccess> {
        self.byte_view_params
            .iter()
            .filter(|((id, _), _)| *id == receiver)
            .min_by(|a, b| a.0.cmp(b.0))
            .map(|(_, access)| access)
    }

    /// Whether an active scope has already materialised `receiver`.
    pub(crate) fn contains(&self, receiver: u32) -> bool {
        self.entries.iter().any(|entry| {
            entry.contract.receiver == receiver
                && matches!(&entry.data, ActiveReceiverData::Address { .. })
        })
    }

    /// Install the first production descriptor consumer (#9254 phase 2): a
    /// rooted receiver address refreshed at every fired back-edge poll.
    ///
    /// Returns `false` for a duplicate receiver. Callers use that to reuse an
    /// outer clone's descriptor instead of shadowing and prematurely removing
    /// it when the inner clone ends.
    pub(crate) fn materialize_poll_refreshed_address(
        &mut self,
        receiver: u32,
        rooted_box_slot: String,
        base_handle_slot: String,
        source_root: String,
        excludes_try: bool,
    ) -> bool {
        if self.contains(receiver) {
            return false;
        }
        let contract = ReceiverDescriptor {
            table: "receiver_descriptors",
            receiver,
            claim: ReceiverClaim::Address,
            boundary: FactBoundary::PollRefresh,
            excludes_try,
        };
        // This is not a descriptive side table any more: installing an active
        // address requires the shared boundary algebra to license the exact
        // relocation point its refresh recipe covers.
        boundary_admits(&contract, RegionEnder::BackEdgePoll)
            .expect("a poll-refreshed receiver descriptor must survive its poll boundary");
        self.entries.push(ActiveReceiverDescriptor {
            contract,
            data: ActiveReceiverData::Address {
                refresh: ReceiverPollRefresh {
                    rooted_box_slot,
                    base_handle_slot,
                    source_root,
                },
                array_validation: None,
            },
        });
        true
    }

    /// Install phase 3's ordinary-counted-loop descriptor.
    ///
    /// The caller supplies the exact region enders after replacing only the
    /// indexed read that will consume this validation with its trusted form.
    /// Both the cached-address and representation contracts must admit every
    /// ender before the entry becomes visible to lowering. A duplicate reuses
    /// an outer descriptor; callers can query [`Self::array_access`] to learn
    /// whether that outer entry is strong enough for their read.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn materialize_region_validated_array(
        &mut self,
        receiver: u32,
        rooted_box_slot: String,
        base_handle_slot: String,
        source_root: String,
        kind: ReceiverArrayValidationKind,
        valid_i1: String,
        enders: &[RegionEnder],
    ) -> Result<bool, BoundaryViolation> {
        if self.contains(receiver) {
            return Ok(false);
        }
        let address_contract = ReceiverDescriptor {
            table: "receiver_descriptors",
            receiver,
            claim: ReceiverClaim::Address,
            boundary: FactBoundary::PollRefresh,
            // The supplied ender list is the proof: an unwind edge below is
            // rejected rather than excused by claiming it was excluded.
            excludes_try: false,
        };
        for &ender in enders {
            boundary_admits(&address_contract, ender)?;
        }
        let representation_contract = ReceiverDescriptor {
            table: "receiver_descriptors[array_validation]",
            receiver,
            claim: ReceiverClaim::Representation,
            boundary: FactBoundary::DynamicExtent,
            excludes_try: false,
        };
        for &ender in enders {
            boundary_admits(&representation_contract, ender)?;
        }
        self.entries.push(ActiveReceiverDescriptor {
            contract: address_contract,
            data: ActiveReceiverData::Address {
                refresh: ReceiverPollRefresh {
                    rooted_box_slot,
                    base_handle_slot,
                    source_root,
                },
                array_validation: Some(ActiveArrayValidation {
                    contract: representation_contract,
                    kind,
                    valid_i1,
                    cold_arm: None,
                }),
            },
        });
        Ok(true)
    }

    /// Install a loop-invariant `receiver.length` value for one dynamic
    /// extent. Unlike an address, this scalar survives every relocation
    /// boundary; ownership still belongs in the descriptor table so the
    /// extent cannot drift from the receiver fact it serves.
    pub(crate) fn materialize_cached_length(&mut self, receiver: u32, slot: String) -> bool {
        let contract = ReceiverDescriptor {
            table: "receiver_descriptors[cached_length]",
            receiver,
            claim: ReceiverClaim::ScalarRelation,
            boundary: FactBoundary::DynamicExtent,
            excludes_try: false,
        };
        self.entries.push(ActiveReceiverDescriptor {
            contract,
            data: ActiveReceiverData::CachedLength { slot },
        });
        true
    }

    /// End the dynamic extent of a cached length without disturbing another
    /// active descriptor payload for the same receiver.
    pub(crate) fn dematerialize_cached_length(&mut self, receiver: u32) -> bool {
        let Some(index) = self.entries.iter().rposition(|entry| {
            entry.contract.receiver == receiver
                && matches!(&entry.data, ActiveReceiverData::CachedLength { .. })
        }) else {
            return false;
        };
        self.entries.remove(index);
        true
    }

    /// The loop-invariant boxed-double length slot for `receiver`.
    pub(crate) fn cached_length_slot(&self, receiver: u32) -> Option<&str> {
        self.entries.iter().rev().find_map(|entry| {
            if entry.contract.receiver != receiver {
                return None;
            }
            match &entry.data {
                ActiveReceiverData::CachedLength { slot } => Some(slot.as_str()),
                ActiveReceiverData::Address { .. }
                | ActiveReceiverData::BoundedIndex { .. }
                | ActiveReceiverData::PackedF64Loop(_)
                | ActiveReceiverData::MaskedWindowArray(_)
                | ActiveReceiverData::BufferView(_)
                | ActiveReceiverData::FieldBase(_) => None,
            }
        })
    }

    /// PR-D: hold the element base of `this.<field>` across a loop. The
    /// contract is an address refreshed at the back-edge poll; every other
    /// ender is refused by the installer's admission, and a cold arm that
    /// may collect re-derives it (`stmt::field_base`). `false` when an
    /// outer loop already holds this field's base.
    pub(crate) fn materialize_field_base(&mut self, base: FieldBase) -> bool {
        if self.field_base(&base.field).is_some() {
            return false;
        }
        let contract = ReceiverDescriptor {
            table: "receiver_descriptors[field_base]",
            receiver: u32::MAX,
            claim: ReceiverClaim::Address,
            boundary: FactBoundary::PollRefresh,
            excludes_try: false,
        };
        boundary_admits(&contract, RegionEnder::BackEdgePoll)
            .expect("a field base must survive its back-edge poll");
        self.entries.push(ActiveReceiverDescriptor {
            contract,
            data: ActiveReceiverData::FieldBase(base),
        });
        true
    }

    /// Whether every held address is a field base and no byte-view proof is
    /// installed: a cold arm that may collect then needs only the field
    /// bases' re-derivation.
    pub(crate) fn only_field_bases(&self) -> bool {
        self.byte_view_params.is_empty()
            && self.entries.iter().all(|entry| {
                matches!(&entry.data, ActiveReceiverData::FieldBase(_))
                    || !matches!(
                        entry.contract.claim,
                        ReceiverClaim::Address | ReceiverClaim::NonMovingAddress
                    )
            })
    }

    /// The active base of `this.<field>`.
    pub(crate) fn field_base(&self, field: &str) -> Option<&FieldBase> {
        self.entries.iter().find_map(|entry| match &entry.data {
            ActiveReceiverData::FieldBase(base) if base.field == field => Some(base),
            _ => None,
        })
    }

    /// Every active field base, outermost first.
    pub(crate) fn field_bases(&self) -> Vec<FieldBase> {
        self.entries
            .iter()
            .filter_map(|entry| match &entry.data {
                ActiveReceiverData::FieldBase(base) => Some(base.clone()),
                _ => None,
            })
            .collect()
    }

    /// The field bases a back-edge poll re-derives, each checked at the
    /// boundary like [`Self::poll_refreshes`].
    pub(crate) fn field_base_refreshes(&self) -> Result<Vec<FieldBase>, BoundaryViolation> {
        let mut out = Vec::new();
        for entry in &self.entries {
            if let ActiveReceiverData::FieldBase(base) = &entry.data {
                boundary_admits(&entry.contract, RegionEnder::BackEdgePoll)?;
                out.push(base.clone());
            }
        }
        Ok(out)
    }

    /// End the loop that holds `field`'s base.
    pub(crate) fn dematerialize_field_base(&mut self, field: &str) -> bool {
        let Some(index) = self.entries.iter().position(|entry| {
            matches!(&entry.data, ActiveReceiverData::FieldBase(base) if base.field == field)
        }) else {
            return false;
        };
        self.entries.remove(index);
        true
    }

    /// Record that `index_local_id` is in bounds for `receiver` throughout a
    /// lexical loop-proof scope. Scalar relations survive safepoints, while
    /// reassignment and scope exit invalidate them through the table APIs
    /// below.
    pub(crate) fn materialize_bounded_index(
        &mut self,
        receiver: u32,
        index_local_id: u32,
        scope_id: u32,
    ) {
        let contract = ReceiverDescriptor {
            table: "receiver_descriptors[bounded_index]",
            receiver,
            claim: ReceiverClaim::ScalarRelation,
            boundary: FactBoundary::ScopeId,
            excludes_try: false,
        };
        self.entries.push(ActiveReceiverDescriptor {
            contract,
            data: ActiveReceiverData::BoundedIndex {
                index_local_id,
                scope_id,
            },
        });
    }

    /// Whether the current descriptor scope proves this exact receiver/index
    /// pair in bounds.
    pub(crate) fn has_bounded_index(&self, receiver: u32, index_local_id: u32) -> bool {
        self.entries.iter().any(|entry| {
            entry.contract.receiver == receiver
                && matches!(
                    &entry.data,
                    ActiveReceiverData::BoundedIndex {
                        index_local_id: active_index,
                        ..
                    } if *active_index == index_local_id
                )
        })
    }

    /// Invalidate bounded-index relations whose receiver or index binding was
    /// reassigned.
    pub(crate) fn invalidate_bounded_indices_for_local(&mut self, local_id: u32) {
        self.entries.retain(|entry| {
            !(entry.contract.receiver == local_id
                && matches!(&entry.data, ActiveReceiverData::BoundedIndex { .. }))
                && !matches!(
                    &entry.data,
                    ActiveReceiverData::BoundedIndex { index_local_id, .. }
                        if *index_local_id == local_id
                )
        });
    }

    /// Install a packed numeric-array representation fact for one guarded
    /// clone. The producing matcher excludes calls and `try`; the remaining
    /// back-edge poll is admitted here by the shared boundary algebra.
    pub(crate) fn materialize_packed_f64_loop(&mut self, fact: PackedF64LoopFact) {
        let contract = ReceiverDescriptor {
            table: "receiver_descriptors[packed_f64_loop]",
            receiver: fact.array_local_id,
            claim: ReceiverClaim::Representation,
            boundary: FactBoundary::ScopeId,
            excludes_try: true,
        };
        boundary_admits(&contract, RegionEnder::BackEdgePoll)
            .expect("a packed representation descriptor must survive its loop poll");
        self.entries.push(ActiveReceiverDescriptor {
            contract,
            data: ActiveReceiverData::PackedF64Loop(fact),
        });
    }

    /// Packed representation facts in installation order. Nested consumers
    /// may reverse this iterator to prefer their innermost scope.
    pub(crate) fn packed_f64_loop_facts(
        &self,
    ) -> impl DoubleEndedIterator<Item = &PackedF64LoopFact> {
        self.entries.iter().filter_map(|entry| match &entry.data {
            ActiveReceiverData::PackedF64Loop(fact) => Some(fact),
            _ => None,
        })
    }

    pub(crate) fn has_packed_f64_loop_facts(&self) -> bool {
        self.packed_f64_loop_facts().next().is_some()
    }

    /// Install a statically bounded masked-window representation fact for one
    /// guarded clone. Its producer admits only a call-free scalar region and
    /// excludes `try`, leaving the loop poll as the sole region boundary.
    pub(crate) fn materialize_masked_window_array(&mut self, fact: MaskedWindowArrayFact) {
        let contract = ReceiverDescriptor {
            table: "receiver_descriptors[masked_window_array]",
            receiver: fact.array_local_id,
            claim: ReceiverClaim::Representation,
            boundary: FactBoundary::ScopeId,
            excludes_try: true,
        };
        boundary_admits(&contract, RegionEnder::BackEdgePoll)
            .expect("a masked-window representation descriptor must survive its loop poll");
        self.entries.push(ActiveReceiverDescriptor {
            contract,
            data: ActiveReceiverData::MaskedWindowArray(fact),
        });
    }

    pub(crate) fn masked_window_array_facts(
        &self,
    ) -> impl DoubleEndedIterator<Item = &MaskedWindowArrayFact> {
        self.entries.iter().filter_map(|entry| match &entry.data {
            ActiveReceiverData::MaskedWindowArray(fact) => Some(fact),
            _ => None,
        })
    }

    /// Install or replace the function-lifetime native storage descriptor for
    /// a Buffer/TypedArray receiver. The pointed-to allocation is non-moving;
    /// all semantic invalidation is expressed by mutating or removing this
    /// payload through the APIs below.
    pub(crate) fn materialize_buffer_view(
        &mut self,
        receiver: u32,
        view: BufferViewSlot,
    ) -> Option<BufferViewSlot> {
        let previous = self.dematerialize_buffer_view(receiver);
        let contract = ReceiverDescriptor {
            table: "receiver_descriptors[buffer_view]",
            receiver,
            claim: ReceiverClaim::NonMovingAddress,
            boundary: FactBoundary::InPlaceDegradation,
            excludes_try: false,
        };
        for ender in [RegionEnder::BackEdgePoll, RegionEnder::UnwindEdge] {
            boundary_admits(&contract, ender)
                .expect("a non-moving buffer-view address survives relocation boundaries");
        }
        self.entries.push(ActiveReceiverDescriptor {
            contract,
            data: ActiveReceiverData::BufferView(view),
        });
        previous
    }

    pub(crate) fn dematerialize_buffer_view(
        &mut self,
        receiver: impl std::borrow::Borrow<u32>,
    ) -> Option<BufferViewSlot> {
        let receiver = *receiver.borrow();
        let index = self.entries.iter().position(|entry| {
            entry.contract.receiver == receiver
                && matches!(&entry.data, ActiveReceiverData::BufferView(_))
        })?;
        let entry = self.entries.remove(index);
        let ActiveReceiverData::BufferView(view) = entry.data else {
            unreachable!("buffer-view lookup selected another descriptor payload")
        };
        Some(view)
    }

    pub(crate) fn contains_buffer_view(&self, receiver: impl std::borrow::Borrow<u32>) -> bool {
        self.buffer_view(receiver).is_some()
    }

    pub(crate) fn buffer_view(
        &self,
        receiver: impl std::borrow::Borrow<u32>,
    ) -> Option<&BufferViewSlot> {
        let receiver = *receiver.borrow();
        self.entries.iter().find_map(|entry| {
            if entry.contract.receiver != receiver {
                return None;
            }
            match &entry.data {
                ActiveReceiverData::BufferView(view) => Some(view),
                _ => None,
            }
        })
    }

    pub(crate) fn buffer_view_mut(
        &mut self,
        receiver: impl std::borrow::Borrow<u32>,
    ) -> Option<&mut BufferViewSlot> {
        let receiver = *receiver.borrow();
        self.entries.iter_mut().find_map(|entry| {
            if entry.contract.receiver != receiver {
                return None;
            }
            match &mut entry.data {
                ActiveReceiverData::BufferView(view) => Some(view),
                _ => None,
            }
        })
    }

    pub(crate) fn buffer_views(&self) -> impl Iterator<Item = (u32, &BufferViewSlot)> {
        self.entries.iter().filter_map(|entry| match &entry.data {
            ActiveReceiverData::BufferView(view) => Some((entry.contract.receiver, view)),
            _ => None,
        })
    }

    pub(crate) fn buffer_views_mut(&mut self) -> impl Iterator<Item = (u32, &mut BufferViewSlot)> {
        self.entries
            .iter_mut()
            .filter_map(|entry| match &mut entry.data {
                ActiveReceiverData::BufferView(view) => Some((entry.contract.receiver, view)),
                _ => None,
            })
    }

    /// Open the Number-local scope of one guarded clone: `locals` hold a
    /// Number at every read inside it. Empty sets are not recorded.
    pub(crate) fn materialize_number_locals(&mut self, scope_id: u32, locals: &[u32]) {
        if !locals.is_empty() {
            self.number_locals.push((scope_id, locals.to_vec()));
        }
    }

    /// Admit `local` to the Number set of the open scope `scope_id` at a flow
    /// point inside it: a masked-window refinement lands strictly after the
    /// statement that wrote a Number, and holds until a write the region cannot
    /// prove Number withdraws it. Returns whether the local was newly admitted.
    pub(crate) fn admit_number_local(&mut self, scope_id: u32, local: u32) -> bool {
        if let Some((_, locals)) = self
            .number_locals
            .iter_mut()
            .find(|(scope, _)| *scope == scope_id)
        {
            if locals.contains(&local) {
                return false;
            }
            locals.push(local);
            return true;
        }
        self.number_locals.push((scope_id, vec![local]));
        true
    }

    /// Withdraw `local` from the Number set of scope `scope_id` (the write just
    /// lowered is not provably a Number). Returns whether it was a member.
    /// Another open scope that proved it by its own fixed point keeps it.
    pub(crate) fn withdraw_number_local(&mut self, scope_id: u32, local: u32) -> bool {
        let Some((_, locals)) = self
            .number_locals
            .iter_mut()
            .find(|(scope, _)| *scope == scope_id)
        else {
            return false;
        };
        let before = locals.len();
        locals.retain(|member| *member != local);
        before != locals.len()
    }

    /// Whether an active clone scope proved `local` a Number.
    pub(crate) fn local_is_number_in_scope(&self, local: u32) -> bool {
        self.number_locals
            .iter()
            .any(|(_, locals)| locals.contains(&local))
    }

    /// End every descriptor fact owned by a lexical proof scope. Each Phase 4
    /// migration adds its scoped payload here, replacing a separate
    /// `retain(scope_id)` discipline at the lowering site. Returns the number
    /// of receiver entries removed; the scope's Number-local set ends too.
    pub(crate) fn dematerialize_scope(&mut self, scope_id: u32) -> usize {
        self.number_locals.retain(|(scope, _)| *scope != scope_id);
        self.raw_callback_locals
            .retain(|(scope, _)| *scope != scope_id);
        self.numeric_callbacks
            .retain(|(scope, _, _)| *scope != scope_id);
        let before = self.entries.len();
        self.entries.retain(|entry| {
            let active_scope = match &entry.data {
                ActiveReceiverData::BoundedIndex { scope_id, .. } => Some(*scope_id),
                ActiveReceiverData::PackedF64Loop(fact) => Some(fact.scope_id),
                ActiveReceiverData::MaskedWindowArray(fact) => Some(fact.scope_id),
                _ => None,
            };
            active_scope != Some(scope_id)
        });
        before - self.entries.len()
    }

    /// End the dynamic extent of one materialised receiver.
    pub(crate) fn dematerialize(&mut self, receiver: u32) -> bool {
        let Some(index) = self.entries.iter().position(|entry| {
            entry.contract.receiver == receiver
                && matches!(&entry.data, ActiveReceiverData::Address { .. })
        }) else {
            return false;
        };
        self.entries.remove(index);
        true
    }

    /// The promotable, precise-root box slot consumed by `LocalGet`.
    pub(crate) fn rooted_box_slot(&self, receiver: u32) -> Option<&str> {
        self.entries.iter().find_map(|entry| match &entry.data {
            ActiveReceiverData::Address { refresh, .. } if entry.contract.receiver == receiver => {
                Some(refresh.rooted_box_slot.as_str())
            }
            _ => None,
        })
    }

    /// The pre-masked base-handle slot consumed by packed address math.
    /// Never a cold-arm entry's (REVIEW-b2-code R1): that handle is believed
    /// only behind its own valid slot (`cold_arm_access`).
    pub(crate) fn base_handle_slot(&self, receiver: u32) -> Option<&str> {
        self.entries.iter().find_map(|entry| match &entry.data {
            ActiveReceiverData::Address {
                refresh,
                array_validation,
            } if entry.contract.receiver == receiver
                && !array_validation
                    .as_ref()
                    .is_some_and(|v| v.cold_arm.is_some()) =>
            {
                Some(refresh.base_handle_slot.as_str())
            }
            _ => None,
        })
    }

    /// Conditional validation and refreshed base handle for an ordinary array
    /// read. A numeric consumer requires the stronger numeric validation; a
    /// plain consumer may reuse either kind.
    pub(crate) fn array_access(
        &self,
        receiver: u32,
        require_numeric: bool,
    ) -> Option<ReceiverArrayAccess> {
        let entry = self.entries.iter().find(|entry| {
            entry.contract.receiver == receiver
                && matches!(&entry.data, ActiveReceiverData::Address { .. })
        })?;
        let ActiveReceiverData::Address {
            refresh,
            array_validation,
        } = &entry.data
        else {
            unreachable!("address lookup selected a non-address descriptor")
        };
        let validation = array_validation.as_ref()?;
        // A cold-arm entry's validity is a slot, read by its own form only.
        if validation.cold_arm.is_some()
            || require_numeric && validation.kind != ReceiverArrayValidationKind::Numeric
        {
            return None;
        }
        Some(ReceiverArrayAccess {
            valid_i1: validation.valid_i1.clone(),
            base_handle_slot: refresh.base_handle_slot.clone(),
        })
    }

    /// b2 (DESIGN-b2 §2–§3): install a cold-arm descriptor for `receiver`.
    ///
    /// `enders` is the region's exact ender list, with each trusted read
    /// (`trusted`: the `IndexGet` addresses `descriptor_read_route` admitted)
    /// reported as `ColdArmCall`. Every ender must be admitted by the
    /// address and the representation contracts, and every OTHER active
    /// entry and scoped table must survive a cold arm
    /// (`cold_arm_refreshes`): the cold arm runs arbitrary code, so nothing
    /// that does not re-derive itself there may be believed across it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn materialize_cold_arm_array(
        &mut self,
        receiver: u32,
        rooted_box_slot: String,
        base_handle_slot: String,
        source_root: String,
        kind: ReceiverArrayValidationKind,
        valid_slot: String,
        enders: &[RegionEnder],
        trusted: Vec<usize>,
    ) -> Result<bool, BoundaryViolation> {
        if self.contains(receiver) {
            return Ok(false);
        }
        if enders.contains(&RegionEnder::ColdArmCall) {
            self.cold_arm_refreshes()?;
        }
        let address_contract = ReceiverDescriptor {
            table: "receiver_descriptors[cold_arm]",
            receiver,
            claim: ReceiverClaim::Address,
            boundary: FactBoundary::ColdArmRefresh,
            excludes_try: false,
        };
        let representation_contract = ReceiverDescriptor {
            table: "receiver_descriptors[cold_arm_validation]",
            receiver,
            claim: ReceiverClaim::Representation,
            boundary: FactBoundary::ColdArmRefresh,
            excludes_try: false,
        };
        for &ender in enders {
            boundary_admits(&address_contract, ender)?;
            boundary_admits(&representation_contract, ender)?;
        }
        self.entries.push(ActiveReceiverDescriptor {
            contract: address_contract,
            data: ActiveReceiverData::Address {
                refresh: ReceiverPollRefresh {
                    rooted_box_slot,
                    base_handle_slot,
                    source_root,
                },
                array_validation: Some(ActiveArrayValidation {
                    contract: representation_contract,
                    kind,
                    valid_i1: valid_slot,
                    cold_arm: Some(trusted),
                }),
            },
        });
        Ok(true)
    }

    /// The cold-arm entry of `receiver`, for a descriptor read.
    pub(crate) fn cold_arm_access(&self, receiver: u32) -> Option<ColdArmArrayAccess> {
        self.entries.iter().find_map(|entry| match &entry.data {
            ActiveReceiverData::Address {
                refresh,
                array_validation: Some(v),
            } if entry.contract.receiver == receiver && v.cold_arm.is_some() => {
                Some(ColdArmArrayAccess {
                    valid_slot: v.valid_i1.clone(),
                    base_handle_slot: refresh.base_handle_slot.clone(),
                    kind: v.kind,
                })
            }
            _ => None,
        })
    }

    /// Whether `index_get` (an `Expr` address) is a read the active region
    /// classified as trusted: it must lower through the descriptor read form
    /// (DESIGN-b2 §1, the lowering-side assertion).
    pub(crate) fn is_trusted_cold_arm_read(&self, index_get: usize) -> bool {
        self.entries.iter().any(|entry| match &entry.data {
            ActiveReceiverData::Address {
                array_validation: Some(v),
                ..
            } => v.cold_arm.as_ref().is_some_and(|t| t.contains(&index_get)),
            _ => false,
        })
    }

    /// Whether any cold-arm entry is active (the call-emission backstop).
    // cold-arm entry query from the descriptor-read work; no call-emission site uses it
    #[allow(dead_code)]
    pub(crate) fn has_cold_arm_entries(&self) -> bool {
        self.entries.iter().any(|entry| {
            matches!(&entry.data, ActiveReceiverData::Address { array_validation: Some(v), .. } if v.cold_arm.is_some())
        })
    }

    /// The `valid` slots of every active cold-arm entry.
    // cold-arm entry query from the descriptor-read work; no call-emission site uses it
    #[allow(dead_code)]
    pub(crate) fn cold_arm_valid_slots(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter_map(|entry| match &entry.data {
                ActiveReceiverData::Address {
                    array_validation: Some(v),
                    ..
                } if v.cold_arm.is_some() => Some(v.valid_i1.clone()),
                _ => None,
            })
            .collect()
    }

    /// The reload recipes of every active cold-arm entry, whatever else is
    /// active (an inner loop's fact): the slow arm always re-reads their
    /// bindings.
    pub(crate) fn cold_arm_reloads(&self) -> Vec<ColdArmRefreshRecipe> {
        self.entries
            .iter()
            .filter_map(|entry| match &entry.data {
                ActiveReceiverData::Address {
                    refresh,
                    array_validation: Some(v),
                } if v.cold_arm.is_some() => Some(ColdArmRefreshRecipe {
                    refresh: refresh.clone(),
                    valid_slot: v.valid_i1.clone(),
                    kind: v.kind,
                }),
                _ => None,
            })
            .collect()
    }

    /// Refresh recipes after a cold call returns (DESIGN-b2 §3–§4), the
    /// mirror of [`Self::poll_refreshes`].
    ///
    /// EVERY active entry, for every receiver and scope, must admit
    /// `ColdArmCall`: only cold-arm descriptors do (they re-derive
    /// themselves); a cached length, a bounded index, a packed or masked
    /// representation, a buffer view, a phase-3 address, and every scoped
    /// Number-local, callback or byte-view proof are refused, since the cold
    /// arm's user code can invalidate each of them.
    pub(crate) fn cold_arm_refreshes(
        &self,
    ) -> Result<Vec<ColdArmRefreshRecipe>, BoundaryViolation> {
        let scoped = |table: &'static str| {
            Err(BoundaryViolation {
                table,
                receiver: 0,
                ender: RegionEnder::ColdArmCall,
                why: "a scoped proof is not re-derived after the cold arm's user code",
            })
        };
        if !self.number_locals.is_empty() {
            return scoped("receiver_descriptors[number_locals]");
        }
        if !self.numeric_callbacks.is_empty() || !self.raw_callback_locals.is_empty() {
            return scoped("receiver_descriptors[callbacks]");
        }
        if !self.byte_view_params.is_empty() {
            return scoped("receiver_descriptors[byte_view_params]");
        }
        let mut out = Vec::new();
        for entry in &self.entries {
            boundary_admits(&entry.contract, RegionEnder::ColdArmCall)?;
            if let ActiveReceiverData::Address {
                refresh,
                array_validation,
            } = &entry.data
            {
                let Some(v) = array_validation else {
                    // An address with no validation admits a cold arm only
                    // under `ColdArmRefresh`, which only cold-arm entries
                    // (always validated) carry.
                    unreachable!("an unvalidated address admitted a cold arm");
                };
                boundary_admits(&v.contract, RegionEnder::ColdArmCall)?;
                out.push(ColdArmRefreshRecipe {
                    refresh: refresh.clone(),
                    valid_slot: v.valid_i1.clone(),
                    kind: v.kind,
                });
            }
        }
        Ok(out)
    }

    /// Refresh recipes admitted at a back-edge poll.
    ///
    /// Every active entry is checked at the boundary before its recipe is
    /// returned. A future consumer that installs an address under the wrong
    /// boundary therefore fails compilation here instead of silently carrying
    /// a stale pointer past a collection.
    pub(crate) fn poll_refreshes(&self) -> Result<Vec<ReceiverPollRefresh>, BoundaryViolation> {
        let mut refreshes = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let ActiveReceiverData::Address {
                refresh,
                array_validation,
            } = &entry.data
            else {
                continue;
            };
            boundary_admits(&entry.contract, RegionEnder::BackEdgePoll)?;
            if let Some(validation) = array_validation {
                boundary_admits(&validation.contract, RegionEnder::BackEdgePoll)?;
                // b2's `handle` negative control drops every re-derivation of
                // a cold-arm handle, the poll's included.
                if validation.cold_arm.is_some()
                    && std::env::var("PERRY_RECEIVER_COLD_ARM_SABOTAGE").as_deref() == Ok("handle")
                {
                    continue;
                }
            }
            refreshes.push(refresh.clone());
        }
        Ok(refreshes)
    }
}

/// Check one descriptor against every ender in its region.
#[cfg(test)]
pub(crate) fn violations_for(
    desc: &ReceiverDescriptor,
    enders: &[RegionEnder],
) -> Vec<BoundaryViolation> {
    enders
        .iter()
        .filter_map(|&e| boundary_admits(desc, e).err())
        .collect()
}

/// Classify a single expression as a region ender.
///
/// `is_inert` proves an operand is a non-pointer primitive — the same
/// injected predicate `loop_purity::loop_may_allocate` takes, so that the two
/// can be held to the same answer (see the phase-1 equivalence test).
///
/// Returns the *first* reason found; an expression can qualify several ways
/// and the caller only needs to know the region ends.
// wrapper without a trusted-operation callback; callers use
// expr_region_ender_with_trusted_operation
#[allow(dead_code)]
pub(crate) fn expr_region_ender(e: &Expr, is_inert: &dyn Fn(&Expr) -> bool) -> Option<RegionEnder> {
    expr_region_ender_with_trusted_operation(e, is_inert, &|_| None)
}

fn expr_region_ender_with_trusted_operation(
    e: &Expr,
    is_inert: &dyn Fn(&Expr) -> bool,
    is_trusted_operation: &dyn Fn(&Expr) -> Option<Option<RegionEnder>>,
) -> Option<RegionEnder> {
    // A production consumer may replace one exact operation with a form whose
    // guard establishes that it cannot dispatch or allocate. Children still
    // run through the ordinary walker before this classification, so trusting
    // `arr[i]` never accidentally trusts an effectful `i`.
    if let Some(reported) = is_trusted_operation(e) {
        return reported;
    }
    match e {
        // ---- Provably not a relocation point -------------------------------
        // Constants, reads of a local/global, and references. No dispatch.
        Expr::Undefined
        | Expr::Null
        | Expr::Bool(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::BigInt(_)
        | Expr::String(_)
        | Expr::This
        | Expr::LocalGet(_)
        | Expr::GlobalGet(_)
        | Expr::FuncRef(_)
        | Expr::ClassMethodHome { .. }
        | Expr::ClassRef(_)
        | Expr::EnumMember { .. } => None,

        // Typed-array and buffer element access: a fixed-layout numeric load,
        // or a store into a backing buffer that never grows. Mirrors
        // `loop_purity::expr_alloc_free`.
        Expr::BufferIndexGet { .. }
        | Expr::Uint8ArrayGet { .. }
        | Expr::BufferIndexSet { .. }
        | Expr::Uint8ArraySet { .. } => None,

        // `===` / `!==` never coerce; `&&` / `||` / `??` run only ToBoolean,
        // which on an object is a tag test. `!x`, `typeof x`, `void x` reach
        // no user-defined conversion. All stay open to operands of any type.
        Expr::Compare {
            op: CompareOp::Eq | CompareOp::Ne,
            ..
        }
        | Expr::Logical { .. }
        | Expr::Unary {
            op: UnaryOp::Not, ..
        }
        | Expr::TypeOf(_)
        | Expr::Void(_) => None,

        // Pure plumbing; the interesting part is in the children, which the
        // caller walks.
        Expr::LocalSet(..) | Expr::Conditional { .. } => None,

        // ---- Coercing operators --------------------------------------------
        // Relational/loose comparison, arithmetic and bitwise `Binary`, the
        // remaining `Unary` forms and `x++` / `x--` all run ToPrimitive /
        // ToNumeric, and a user-defined `valueOf` / `Symbol.toPrimitive` /
        // `toString` is arbitrary JS: it allocates, and it collects.
        //
        // `is_inert` is applied to the WHOLE node, not to the operands, which
        // is what `loop_purity` does. Recursing into operands does not see the
        // dispatch — `a < b` over two plain locals recurses clean while the
        // comparison itself can call user code, the hole #6975 closed one
        // abstraction over.
        Expr::Compare { .. } | Expr::Binary { .. } | Expr::Unary { .. } | Expr::Update { .. } => {
            if is_inert(e) {
                None
            } else {
                Some(RegionEnder::Coercion)
            }
        }

        // c1: a Math intrinsic over proven Numbers emits no call
        // (`expr::math_intrinsic_operands`); any other Math form keeps the
        // `Unmodelled` catch-all.
        e if crate::expr::math_intrinsic_operands(e).is_some() && is_inert(e) => None,

        // ---- Suspension ----------------------------------------------------
        // Control reaches the microtask pump, whose outermost boundary runs
        // the moving minor collection.
        Expr::Await(_, _) | Expr::Yield { .. } | Expr::AsyncFirstCall { .. } => {
            Some(RegionEnder::Suspension)
        }

        // ---- Calls ---------------------------------------------------------
        // Phase 1 does not consult `gc_call_effects::classify_direct_callee`:
        // that keys off an emitted IR symbol name and this is an HIR walk, so
        // every call is an ender. Conservative, and the direction that keeps
        // the soundness implication below exact. Phase 2 is where a direct
        // call to an audited non-collecting helper stops ending a region.
        Expr::Call { .. }
        | Expr::RegionCall { .. }
        | Expr::CallSpread { .. }
        | Expr::NativeMethodCall { .. }
        | Expr::StaticMethodCall { .. }
        | Expr::SuperCall(_, _)
        | Expr::SuperCallSpread(_)
        | Expr::SuperMethodCall { .. }
        | Expr::SuperMethodCallSpread { .. }
        | Expr::ObjectSuperMethodCall { .. }
        | Expr::New { .. }
        | Expr::NewDynamic { .. }
        | Expr::NewDynamicSpread { .. } => Some(RegionEnder::CollectingCall),

        // ---- Allocating operations with no callee in source ----------------
        // #8583's blind spot: these lower to an allocating runtime helper that
        // RS4GC gives a statepoint, but carry no callee name.
        Expr::Object(_)
        | Expr::ObjectSpread { .. }
        | Expr::ObjectAssign { .. }
        | Expr::Array(_, _)
        | Expr::ArraySpread(_)
        | Expr::Closure { .. }
        | Expr::PropertySet { .. }
        | Expr::PropertyUpdate { .. }
        | Expr::IndexSet { .. }
        | Expr::IndexUpdate { .. } => Some(RegionEnder::AllocatingOperation),

        // ---- Reads that can reach user code --------------------------------
        // A generic property or index READ can hit an accessor or a proxy
        // trap, both arbitrary JS. `collectors::safepoint_sites` deliberately
        // does NOT count these, because over-counting reads would over-spill a
        // read-heavy hot loop and its consumer only needs a spill estimate. A
        // region model has the opposite obligation: missing one licenses a
        // stale cached address. `loop_purity` excludes them for the same
        // reason, via its `_ => false` arm.
        Expr::PropertyGet { .. } | Expr::IndexGet { .. } | Expr::RegionOut { .. } => {
            Some(RegionEnder::CollectingCall)
        }

        // ---- Everything else -----------------------------------------------
        // Assume it collects. Adding a variant to the allowlist above requires
        // an argument; landing a new HIR variant does not silently widen a
        // region.
        _ => Some(RegionEnder::Unmodelled),
    }
}

/// Every region ender reachable from `stmts` and `controls`, without
/// descending into nested closures (a closure is its own frame, and its
/// regions are its own).
///
/// Duplicates are preserved: the count is meaningful to a caller forming
/// maximal regions, and de-duplicating would hide a second ender of the same
/// kind at a different point.
#[cfg(test)]
pub(crate) fn region_enders_in_stmts(
    stmts: &[Stmt],
    controls: &[&Expr],
    is_inert: &dyn Fn(&Expr) -> bool,
) -> Vec<RegionEnder> {
    region_enders_in_stmts_with_trusted_operations(stmts, controls, is_inert, &|_| false)
}

/// Region walk used by a guarded consumer that replaces a precisely matched
/// operation with a non-dispatching form. Only the operation node is trusted;
/// its children retain normal ender classification and execution order.
pub(crate) fn region_enders_in_stmts_with_trusted_operations(
    stmts: &[Stmt],
    controls: &[&Expr],
    is_inert: &dyn Fn(&Expr) -> bool,
    is_trusted_operation: &dyn Fn(&Expr) -> bool,
) -> Vec<RegionEnder> {
    region_enders_in_stmts_classified(stmts, controls, is_inert, &|e| {
        is_trusted_operation(e).then_some(None)
    })
}

/// The region walk with a classifier for replaced operations: `Some(None)`
/// for an operation whose replacement cannot dispatch or allocate (phase 3),
/// `Some(Some(ender))` for one that reports its own ender instead of the
/// generic one (b2's descriptor read: `ColdArmCall`), `None` for the
/// ordinary classification. Children are classified normally either way.
pub(crate) fn region_enders_in_stmts_classified(
    stmts: &[Stmt],
    controls: &[&Expr],
    is_inert: &dyn Fn(&Expr) -> bool,
    is_trusted_operation: &dyn Fn(&Expr) -> Option<Option<RegionEnder>>,
) -> Vec<RegionEnder> {
    let mut out = Vec::new();
    for s in stmts {
        enders_in_stmt(s, is_inert, is_trusted_operation, &mut out);
    }
    for c in controls {
        enders_in_expr(c, is_inert, is_trusted_operation, &mut out);
    }
    out
}

/// The enders evaluating `e` reaches, in execution order (no trusted
/// operations): b2 refuses a trusted read whose index has any.
pub(crate) fn region_enders_in_expr(
    e: &Expr,
    is_inert: &dyn Fn(&Expr) -> bool,
) -> Vec<RegionEnder> {
    let mut out = Vec::new();
    enders_in_expr(e, is_inert, &|_| None, &mut out);
    out
}

fn enders_in_expr(
    e: &Expr,
    is_inert: &dyn Fn(&Expr) -> bool,
    is_trusted_operation: &dyn Fn(&Expr) -> Option<Option<RegionEnder>>,
    out: &mut Vec<RegionEnder>,
) {
    // Child expressions execute before the operation represented by their
    // parent (`f(makeClosure())` allocates the closure before it calls `f`).
    // Region boundaries are ordered data once a lowering path consumes them,
    // so a pre-order walk would put the call before the allocation.
    perry_hir::walker::walk_expr_children(e, &mut |child| {
        enders_in_expr(child, is_inert, is_trusted_operation, out)
    });
    if let Some(r) = expr_region_ender_with_trusted_operation(e, is_inert, is_trusted_operation) {
        out.push(r);
    }
}

fn enders_in_stmt(
    s: &Stmt,
    is_inert: &dyn Fn(&Expr) -> bool,
    is_trusted_operation: &dyn Fn(&Expr) -> Option<Option<RegionEnder>>,
    out: &mut Vec<RegionEnder>,
) {
    match s {
        // A throw is an unwind edge *and* the helper allocates the Error.
        Stmt::Throw(e) => {
            enders_in_expr(e, is_inert, is_trusted_operation, out);
            out.push(RegionEnder::UnwindEdge);
        }
        Stmt::Let { init: Some(e), .. } | Stmt::Expr(e) | Stmt::Return(Some(e), _) => {
            enders_in_expr(e, is_inert, is_trusted_operation, out)
        }
        Stmt::Let { init: None, .. } | Stmt::Return(None, _) => {}
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            enders_in_expr(condition, is_inert, is_trusted_operation, out);
            for st in then_branch {
                enders_in_stmt(st, is_inert, is_trusted_operation, out);
            }
            if let Some(else_branch) = else_branch {
                for st in else_branch {
                    enders_in_stmt(st, is_inert, is_trusted_operation, out);
                }
            }
        }
        // A nested loop's back-edge poll is a relocation point for the
        // *enclosing* region too — this is why the armed-poll refresh reloads
        // every active receiver cache, not just the innermost scope's.
        Stmt::While { condition, body } => {
            enders_in_expr(condition, is_inert, is_trusted_operation, out);
            for st in body {
                enders_in_stmt(st, is_inert, is_trusted_operation, out);
            }
            out.push(RegionEnder::BackEdgePoll);
        }
        Stmt::DoWhile { body, condition } => {
            for st in body {
                enders_in_stmt(st, is_inert, is_trusted_operation, out);
            }
            enders_in_expr(condition, is_inert, is_trusted_operation, out);
            out.push(RegionEnder::BackEdgePoll);
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(init) = init {
                enders_in_stmt(init, is_inert, is_trusted_operation, out);
            }
            if let Some(condition) = condition {
                enders_in_expr(condition, is_inert, is_trusted_operation, out);
            }
            for st in body {
                enders_in_stmt(st, is_inert, is_trusted_operation, out);
            }
            if let Some(update) = update {
                enders_in_expr(update, is_inert, is_trusted_operation, out);
            }
            out.push(RegionEnder::BackEdgePoll);
        }
        Stmt::Labeled { body, .. } => enders_in_stmt(body, is_inert, is_trusted_operation, out),
        // Every statement in a `try` body may divert to the handler.
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            for st in body {
                enders_in_stmt(st, is_inert, is_trusted_operation, out);
            }
            out.push(RegionEnder::UnwindEdge);
            if let Some(catch) = catch {
                for st in &catch.body {
                    enders_in_stmt(st, is_inert, is_trusted_operation, out);
                }
            }
            if let Some(finally) = finally {
                for st in finally {
                    enders_in_stmt(st, is_inert, is_trusted_operation, out);
                }
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            enders_in_expr(discriminant, is_inert, is_trusted_operation, out);
            for c in cases {
                if let Some(t) = &c.test {
                    enders_in_expr(t, is_inert, is_trusted_operation, out);
                }
                for st in &c.body {
                    enders_in_stmt(st, is_inert, is_trusted_operation, out);
                }
            }
        }
        Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => {}
    }
}

/// The phase-1 equivalence check.
///
/// `loop_purity::loop_may_allocate` is the shipping, audited answer to "can
/// this loop body reach a collection point". The model must be **no weaker**
/// than it:
///
/// > if the model finds no relocation point other than a back-edge poll, then
/// > `loop_may_allocate` must also have proven the body alloc-free.
///
/// That is the direction with teeth. The model's whole purpose is to license
/// believing a fact across a span of code; a span the model calls clean and
/// `loop_may_allocate` does not is either a real hole in the model or a real
/// imprecision in `loop_may_allocate`, and phase 1 exists to find out which
/// before a lowering path depends on the answer. Writing this file the
/// obvious way — enumerate the enders, default to "safe" — put three such
/// holes in it (generic `IndexGet`/`PropertyGet` reaching an accessor,
/// `Expr::Closure` allocating, and `is_inert` applied per-operand instead of
/// to the whole coercing node). Inverting the match to an allowlist with an
/// `Unmodelled` catch-all is what closes that class.
///
/// **The converse is deliberately not asserted.** `loop_may_allocate` answers
/// `true` for any statement it does not model — `Return`, `Switch`, `Throw`,
/// `Try` all fall to its `_ => false` arm — which is imprecision, not a
/// collection point. Requiring equality would force this model to inherit
/// that imprecision and would make a `return` inside a region end it, which is
/// wrong.
#[cfg(test)]
pub(crate) fn model_is_no_weaker_than_loop_purity(
    body: &[Stmt],
    controls: &[&Expr],
    is_inert: &dyn Fn(&Expr) -> bool,
) -> bool {
    let enders = region_enders_in_stmts(body, controls, is_inert);
    let model_finds_relocation = enders
        .iter()
        .any(|e| !matches!(e, RegionEnder::BackEdgePoll));
    // no relocation found  =>  loop_purity proved it alloc-free
    model_finds_relocation || !loop_purity::loop_may_allocate(body, controls, is_inert)
}
