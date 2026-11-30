use serde::Serialize;

use super::{materialize::MaterializationReason, rep::LoweredValue};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BufferElem {
    I8,
    U8,
    U8Clamped,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl BufferElem {
    /// Whether an indexed read produces a JavaScript Number. Keep this
    /// exhaustive so adding a BigInt-backed element representation cannot
    /// silently broaden numeric-expression proofs.
    pub(crate) fn is_number_valued(&self) -> bool {
        matches!(
            self,
            Self::I8
                | Self::U8
                | Self::U8Clamped
                | Self::I16
                | Self::U16
                | Self::I32
                | Self::U32
                | Self::F32
                | Self::F64
        )
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BufferIndexUnit {
    Byte,
    Element,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BufferEndian {
    Native,
    Little,
    Big,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct BufferAccessFacts {
    pub access_width_bytes: u32,
    pub index_unit: BufferIndexUnit,
    pub element_width_bytes: u32,
    pub endian: BufferEndian,
    pub signed: bool,
    pub floating: bool,
    pub bounds_width_units: u32,
    pub view_length: Option<String>,
    pub view_byte_offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BoundsProof {
    LoopGuard,
    MinLength,
    ExplicitGuard,
    /// The fast copy of a counter-versioned loop (`stmt/loops/overflow_exit/lower.rs::
    /// lower_overflow_exit_for`): a loop-entry check on the ACTUAL i32 values
    /// — counter `>= 0`, step `>= 0`, `bound + step` inside i32 and
    /// `bound + width <= length` — plus the guard the copy re-tests on the
    /// counter's slot every iteration put every access in bounds. Unlike
    /// the other proofs it is a fact about the lowered index, so the access
    /// needs no per-access check.
    EntryGuard,
    // #854: bounds-proof variant matched by uses_unsound_explicit_assume_guard
    // but not yet constructed by any proof emitter; kept as part of the
    // serialized BoundsProof contract.
    #[allow(dead_code)]
    ExplicitAssume,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BoundsState {
    Unknown,
    Proven { proof: BoundsProof },
    Guarded { guard_id: String },
}

impl BoundsState {
    pub(crate) fn allows_inbounds(&self) -> bool {
        matches!(self, Self::Proven { .. } | Self::Guarded { .. })
    }

    pub(crate) fn uses_unsound_explicit_assume_guard(&self) -> bool {
        match self {
            Self::Proven {
                proof: BoundsProof::ExplicitAssume,
            } => true,
            Self::Guarded { guard_id } => guard_id == "explicit_assume",
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AliasState {
    Unknown,
    MayAlias,
    NoAliasProven,
    // #854: alias-state variant matched by allows_noalias but not yet
    // constructed by any alias-guard emitter; kept as part of the serialized
    // AliasState contract.
    #[allow(dead_code)]
    NoAliasGuarded {
        guard_id: String,
    },
}

impl AliasState {
    pub(crate) fn allows_noalias(&self) -> bool {
        matches!(self, Self::NoAliasProven | Self::NoAliasGuarded { .. })
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BufferAccessMode {
    UncheckedNative,
    CheckedNative,
    DynamicFallback,
}

/// Whether the data pointer cached for a tracked buffer view still names the
/// receiver's current storage. This is distinct from aliasing: a pointer may
/// safely alias another view, while exposing an inline typed array's `.buffer`
/// can make the cached pointer stale by rebinding the receiver to materialized
/// backing storage.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum BufferViewPointerState {
    Stable,
    Invalidated { reason: MaterializationReason },
}

impl BufferViewPointerState {
    pub(crate) fn is_stable(&self) -> bool {
        matches!(self, Self::Stable)
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) struct BufferViewRep {
    pub data_ptr: String,
    pub length: String,
    pub elem: BufferElem,
    pub element_width_bytes: u32,
    pub index_unit: BufferIndexUnit,
    pub view_byte_offset: Option<i64>,
    pub length_offset_from_data: i32,
    pub bounds: BoundsState,
    pub alias: AliasState,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct NativeOwnedViewFact {
    pub owner_local_id: u32,
    pub owner_root_state: String,
    pub disposed_state: String,
    pub byte_offset: Option<i64>,
    pub byte_length: Option<i64>,
    pub element_width_bytes: u32,
    pub alias_group: String,
    pub pointer_free_backing: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct NativeOwnedViewSlot {
    pub owner_local_id: u32,
    pub byte_offset: Option<i64>,
    pub byte_length: Option<i64>,
    pub owner_rooted: bool,
    pub disposed: bool,
    pub pointer_free_backing: bool,
}

impl NativeOwnedViewSlot {
    pub(crate) fn fact(
        &self,
        element_width_bytes: u32,
        alias_group: String,
    ) -> NativeOwnedViewFact {
        NativeOwnedViewFact {
            owner_local_id: self.owner_local_id,
            owner_root_state: if self.owner_rooted {
                "rooted"
            } else {
                "missing"
            }
            .to_string(),
            disposed_state: if self.disposed { "disposed" } else { "alive" }.to_string(),
            byte_offset: self.byte_offset,
            byte_length: self.byte_length,
            element_width_bytes,
            alias_group,
            pointer_free_backing: self.pointer_free_backing,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct BufferViewSlot {
    pub data_slot: String,
    pub length_slot: Option<String>,
    pub scope_idx: Option<u32>,
    pub elem: BufferElem,
    pub element_width_bytes: u32,
    pub index_unit: BufferIndexUnit,
    pub view_byte_offset: Option<i64>,
    pub length_offset_from_data: i32,
    pub alias: AliasState,
    pub length_source: Option<LengthSource>,
    pub native_owned: Option<NativeOwnedViewSlot>,
    pub pointer_state: BufferViewPointerState,
    /// Representation-selection Phase 2: `true` when the receiver is PROVEN to
    /// be a freshly-constructed inline-storage (non-view) typed array /
    /// buffer — the construction form was a length or plain-array source,
    /// never an `ArrayBuffer` — AND its binding is sealed: no use can hand the
    /// array to code that reads its `.buffer` (`collectors::spec_abi_sites`,
    /// `buffer_exposed_bindings`). Construction alone proves nothing lasting:
    /// observing `.buffer` rebinds a typed array to an external backing (its
    /// elements stop living at `header + 16`), and `buffer.transfer()` then
    /// detaches it (length 0). Only the seal makes the header storage stay
    /// inline with a fixed length, so the checked-native element access tier
    /// (`expr/proven_view_access.rs`) may derive data/length from the header
    /// with a plain bounds compare and NO kind/view guard. The storage never
    /// moves either way (GC marks `GC_TYPE_TYPED_ARRAY`/`GC_TYPE_BUFFER`
    /// non-movable).
    pub storage_inline_proven: bool,
    /// `storage_inline_proven` was cleared only because a statement may hand
    /// the receiver to code that reads its `.buffer` (`distrust_view`); no
    /// exposure was lowered on it since. The elements most likely still sit
    /// inline, which only a guarded access may bet on (`ta_param_f64_read.rs`).
    pub inline_until_exposed: bool,
    /// The receiver's length cannot change while this view is live: a sealed
    /// fresh construction (see `storage_inline_proven`) or a `TaPtr` param,
    /// whose call sites pass only sealed bindings. Only then may a length read
    /// through the header be an `!invariant.load`. Any other view (a declared
    /// `Buffer` param, a reassignment refresh) may be detached by JS between
    /// two reads, so its length is reloaded with a plain load.
    pub length_fixed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LengthSource {
    Local { id: u32, addend: i64 },
    Constant(i64),
    Unknown,
}

#[derive(Debug, Clone)]
pub(crate) struct BoundedBufferIndex {
    pub index_local_id: u32,
    pub buffer_local_id: u32,
    pub scope_id: u32,
    pub bounds_width_units: u32,
    pub bounds: BoundsState,
}

#[derive(Debug, Clone)]
pub(crate) struct GuardedBufferIndex {
    pub index_local_id: u32,
    pub buffer_local_id: u32,
    pub scope_id: u32,
    pub bounds_width_units: u32,
    pub guard_id: String,
}

#[derive(Debug, Clone)]
pub(crate) struct BufferAccessProof {
    pub buffer_local_id: u32,
    pub view: BufferViewSlot,
    pub index: LoweredValue,
    /// `[lo, hi]` containing the lowered index for EVERY operand value: the
    /// index is built only from literals and ToInt32/ToUint32-wrapping
    /// operators (`collectors::static_index_window`), so the bounds check can
    /// test `hi` instead of the index and does not vary inside a loop.
    pub index_window: Option<(i64, i64)>,
    pub access_mode: BufferAccessMode,
    pub bounds: BoundsState,
    // #854: in-progress buffer-access fact bundle (Debug field); populated path
    // not yet wired, no consumer reads it.
    #[allow(dead_code)]
    pub facts: BufferAccessFacts,
    pub alias: AliasState,
    pub may_emit_inbounds: bool,
    pub may_emit_noalias: bool,
}
