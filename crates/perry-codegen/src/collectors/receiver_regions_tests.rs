//! Tests for the receiver-region model and its active descriptor table (#9254).
//!
//! Two jobs. The first half pins the boundary algebra — in particular the
//! unwind rule, which no fact table expresses today and which is therefore the
//! part with no shipping implementation to check against. The active-table
//! tests cover phase 2's first consumer. The second half is the equivalence
//! lint: the model held against `loop_purity::loop_may_allocate`, a shipping
//! audited predicate, on a shared battery.
//!
//! The battery is the load-bearing artifact. Three unsoundnesses in the first
//! draft of the model survived review and died here.

use super::receiver_regions::*;
use crate::collectors::receiver_regions::ArraySlots;
use perry_hir::types::Type;
use perry_hir::{BinaryOp, CatchClause, CompareOp, Expr, Stmt, UnaryOp, UpdateOp};

// ---------------------------------------------------------------------------
// Shared fixtures. `stub_inert` mirrors `loop_purity`'s own test stub exactly,
// so a battery entry means the same thing to both predicates.
// ---------------------------------------------------------------------------

/// A local the real `expr_is_inert_primitive` would prove a non-pointer
/// primitive.
const NUM: u32 = 1;
const NUM2: u32 = 2;
/// A local it would refuse: `any`-typed / shadow-slotted / a module global —
/// one that can hold an object with a user-defined `valueOf`.
const OBJ: u32 = 9;

fn stub_inert(e: &Expr) -> bool {
    match e {
        Expr::Undefined | Expr::Null | Expr::Bool(_) | Expr::Number(_) | Expr::Integer(_) => true,
        Expr::LocalGet(id) | Expr::Update { id, .. } => *id == NUM || *id == NUM2,
        // Mirror quiet::inert_operation for a store proven to have
        // a Number key and primitive value on the fixture's byte view.
        Expr::BufferIndexSet {
            buffer,
            index,
            value,
            ..
        } => {
            matches!(buffer.as_ref(), Expr::LocalGet(OBJ))
                && matches!(index.as_ref(), Expr::LocalGet(NUM | NUM2))
                && stub_inert(value)
        }
        Expr::Unary { operand, .. } => stub_inert(operand),
        Expr::Compare { left, right, .. } | Expr::Binary { left, right, .. } => {
            stub_inert(left) && stub_inert(right)
        }
        // c1: mirrors `expr_is_inert_primitive`'s Math-intrinsic and
        // conditional arms (a stub-inert operand stands for a proven Number).
        e if crate::expr::math_intrinsic_operands(e).is_some() => {
            crate::expr::math_intrinsic_operands(e)
                .unwrap()
                .iter()
                .all(stub_inert)
        }
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => stub_inert(condition) && stub_inert(then_expr) && stub_inert(else_expr),
        _ => false,
    }
}

fn enders(body: &[Stmt]) -> Vec<RegionEnder> {
    region_enders_in_stmts(body, &[], &stub_inert)
}

fn has(body: &[Stmt], e: RegionEnder) -> bool {
    enders(body).contains(&e)
}

fn num(id: u32) -> Expr {
    Expr::LocalGet(id)
}

fn call(args: Vec<Expr>) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::Undefined),
        args,
        type_args: vec![],
        byte_offset: 0,
        callee_text: None,
    }
}

fn add(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn lt(left: Expr, right: Expr) -> Expr {
    Expr::Compare {
        byte_offset: 0,
        op: CompareOp::Lt,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn closure(body: Vec<Stmt>) -> Expr {
    Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id: 0,
        params: vec![],
        return_type: Type::Any,
        body,
        captures: vec![],
        mutable_captures: vec![],
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: false,
        is_async: false,
        is_generator: false,
        is_strict: false,
    }
}

/// A descriptor in the shape of one of the real tables.
fn desc(
    table: &'static str,
    claim: ReceiverClaim,
    boundary: FactBoundary,
    excludes_try: bool,
) -> ReceiverDescriptor {
    ReceiverDescriptor {
        table,
        receiver: OBJ,
        claim,
        boundary,
        excludes_try,
    }
}

/// Cached-length and bounded-index descriptor payloads are values, not
/// addresses.
fn cached_length_desc() -> ReceiverDescriptor {
    desc(
        "receiver_descriptors[cached_length]",
        ReceiverClaim::ScalarRelation,
        FactBoundary::DynamicExtent,
        false,
    )
}

/// `receiver_descriptors`: an address, reloaded at the poll, inside a region
/// the packed matcher keeps free of `Stmt::Try`.
fn poll_refreshed_receiver_desc() -> ReceiverDescriptor {
    desc(
        "receiver_descriptors",
        ReceiverClaim::Address,
        FactBoundary::PollRefresh,
        true,
    )
}

/// A buffer-view descriptor names non-moving storage, is function-lifetime,
/// degrades in place, and has no region that excludes `Stmt::Try`.
fn buffer_view_desc() -> ReceiverDescriptor {
    desc(
        "receiver_descriptors[buffer_view]",
        ReceiverClaim::NonMovingAddress,
        FactBoundary::InPlaceDegradation,
        false,
    )
}

/// The packed-f64 descriptor payload is a representation claim, scope-id
/// bounded, inside a matcher that rejects `Stmt::Try`.
fn packed_f64_desc() -> ReceiverDescriptor {
    desc(
        "receiver_descriptors[packed_f64_loop]",
        ReceiverClaim::Representation,
        FactBoundary::ScopeId,
        true,
    )
}

const ALL_ENDERS: [RegionEnder; 6] = [
    RegionEnder::CollectingCall,
    RegionEnder::AllocatingOperation,
    RegionEnder::Coercion,
    RegionEnder::Suspension,
    RegionEnder::UnwindEdge,
    RegionEnder::BackEdgePoll,
];

// ---------------------------------------------------------------------------
// The boundary algebra.
// ---------------------------------------------------------------------------

/// A moving collection changes an object's ADDRESS, never its length. This is
/// the reason a cached-length descriptor needs no safepoint logic at all, and
/// it has to fall out of the model rather than be special-cased per table.
#[test]
fn a_scalar_relation_survives_every_relocation_point() {
    let d = cached_length_desc();
    for e in ALL_ENDERS {
        assert!(
            boundary_admits(&d, e).is_ok(),
            "a length/bounds VALUE must survive {e:?} — relocation moves the object, not the number"
        );
    }
    assert!(violations_for(&d, &ALL_ENDERS).is_empty());
}

/// The active receiver-descriptor contract: the cache is reloaded on the
/// armed arm of the poll, which is the only collection point a call-free
/// clone has.
#[test]
fn a_cached_address_survives_the_poll_only_with_a_refresh_recipe() {
    assert!(
        boundary_admits(&poll_refreshed_receiver_desc(), RegionEnder::BackEdgePoll).is_ok(),
        "PollRefresh is written for exactly this ender"
    );

    // The same claim under any other boundary mechanism is a stale pointer.
    for boundary in [
        FactBoundary::ScopeId,
        FactBoundary::DynamicExtent,
        FactBoundary::InPlaceDegradation,
        FactBoundary::Never,
    ] {
        let d = desc("hypothetical", ReceiverClaim::Address, boundary, true);
        let v = boundary_admits(&d, RegionEnder::BackEdgePoll)
            .expect_err("a cached address with no refresh recipe cannot cross a poll");
        assert_eq!(v.ender, RegionEnder::BackEdgePoll);
    }
}

/// Phase 2's first production consumer keeps the box, masked handle and
/// authoritative source together, and runs the boundary algebra before the
/// poll lowering can consume their refresh recipe.
#[test]
fn active_descriptor_table_owns_lookup_refresh_and_dynamic_extent() {
    let mut table = ReceiverDescriptorTable::default();
    assert!(table.materialize_poll_refreshed_address(
        OBJ,
        "%box.root".into(),
        "%base.handle".into(),
        "%source.root".into(),
        true,
    ));
    assert_eq!(table.rooted_box_slot(OBJ), Some("%box.root"));
    assert_eq!(table.base_handle_slot(OBJ), Some("%base.handle"));

    // An inner clone reuses the outer materialisation rather than installing
    // an entry it would remove while the outer clone is still active.
    assert!(!table.materialize_poll_refreshed_address(
        OBJ,
        "%inner.box".into(),
        "%inner.handle".into(),
        "%inner.source".into(),
        true,
    ));
    assert!(table.materialize_poll_refreshed_address(
        OBJ + 1,
        "%other.box".into(),
        "%other.handle".into(),
        "%other.source".into(),
        true,
    ));

    assert_eq!(
        table
            .poll_refreshes()
            .expect("PollRefresh must admit BackEdgePoll"),
        vec![
            ReceiverPollRefresh {
                rooted_box_slot: "%box.root".into(),
                base_handle_slot: "%base.handle".into(),
                source_root: "%source.root".into(),
            },
            ReceiverPollRefresh {
                rooted_box_slot: "%other.box".into(),
                base_handle_slot: "%other.handle".into(),
                source_root: "%other.source".into(),
            },
        ]
    );
    assert!(table.dematerialize(OBJ + 1));
    assert_eq!(table.rooted_box_slot(OBJ), Some("%box.root"));
    assert!(table.dematerialize(OBJ));
    assert_eq!(table.rooted_box_slot(OBJ), None);
    assert!(table.poll_refreshes().unwrap().is_empty());
    assert!(!table.dematerialize(OBJ));
}

#[test]
fn cached_length_is_a_coexisting_descriptor_payload_with_its_own_extent() {
    let mut table = ReceiverDescriptorTable::default();
    assert!(table.materialize_cached_length(OBJ, "%length".into()));
    assert_eq!(table.cached_length_slot(OBJ), Some("%length"));
    assert!(table.materialize_cached_length(OBJ, "%nested".into()));
    assert_eq!(table.cached_length_slot(OBJ), Some("%nested"));
    assert!(table.dematerialize_cached_length(OBJ));
    assert_eq!(table.cached_length_slot(OBJ), Some("%length"));

    // A scalar fact and a poll-refreshed address for one receiver coexist;
    // ending either extent must leave the other one intact.
    assert!(table.materialize_poll_refreshed_address(
        OBJ,
        "%box.root".into(),
        "%base.handle".into(),
        "%source.root".into(),
        true,
    ));
    assert!(table.dematerialize_cached_length(OBJ));
    assert_eq!(table.cached_length_slot(OBJ), None);
    assert_eq!(table.base_handle_slot(OBJ), Some("%base.handle"));
    assert!(!table.dematerialize_cached_length(OBJ));
    assert!(table.dematerialize(OBJ));
}

#[test]
fn bounded_indices_share_scope_and_reassignment_invalidation() {
    let mut table = ReceiverDescriptorTable::default();
    table.materialize_bounded_index(OBJ, NUM, 7);
    table.materialize_bounded_index(OBJ, NUM, 8);
    table.materialize_bounded_index(OBJ + 1, NUM2, 8);
    assert!(table.has_bounded_index(OBJ, NUM));

    assert_eq!(table.dematerialize_scope(7), 1);
    assert!(table.has_bounded_index(OBJ, NUM));
    table.invalidate_bounded_indices_for_local(NUM);
    assert!(!table.has_bounded_index(OBJ, NUM));
    assert!(table.has_bounded_index(OBJ + 1, NUM2));
    table.invalidate_bounded_indices_for_local(OBJ + 1);
    assert!(!table.has_bounded_index(OBJ + 1, NUM2));
}

#[test]
fn representation_payloads_use_the_common_scope_boundary() {
    let mut table = ReceiverDescriptorTable::default();
    table.materialize_packed_f64_loop(crate::expr::PackedF64LoopFact {
        index_local_id: NUM,
        array_local_id: OBJ,
        scope_id: 17,
        guard_id: "%guard".into(),
        store_side_exit_label: "slow".into(),
        array_kind: crate::expr::PackedNumericLoopKind::F64,
        allow_holes: false,
        window_validated: true,
        affine_indices: false,
    });
    let fact = table
        .packed_f64_loop_facts()
        .next()
        .expect("packed descriptor must be queryable");
    assert_eq!(fact.array_local_id, OBJ);
    assert!(table.has_packed_f64_loop_facts());
    table.materialize_masked_window_array(crate::expr::MaskedWindowArrayFact {
        array_local_id: OBJ + 1,
        scope_id: 17,
        guard_id: "%window.guard".into(),
        min_idx: 0,
        max_idx_exclusive: 16,
        values_i32: false,
        elem: crate::expr::MaskedWindowElem::PlainF64,
        allows_stores: false,
        elements_slot: None,
    });
    assert_eq!(
        table
            .masked_window_array_facts()
            .next()
            .expect("masked descriptor must be queryable")
            .max_idx_exclusive,
        16
    );
    assert_eq!(table.dematerialize_scope(17), 2);
    assert!(!table.has_packed_f64_loop_facts());
    assert!(table.masked_window_array_facts().next().is_none());
}

fn test_buffer_view(data_slot: &str) -> crate::native_value::BufferViewSlot {
    crate::native_value::BufferViewSlot {
        data_slot: data_slot.into(),
        length_slot: None,
        scope_idx: Some(3),
        elem: crate::native_value::BufferElem::U8,
        element_width_bytes: 1,
        index_unit: crate::native_value::BufferIndexUnit::Byte,
        view_byte_offset: Some(0),
        length_offset_from_data: -8,
        alias: crate::native_value::AliasState::NoAliasProven,
        length_source: Some(crate::native_value::LengthSource::Constant(32)),
        native_owned: None,
        pointer_state: crate::native_value::BufferViewPointerState::Stable,
        storage_inline_proven: true,
        inline_until_exposed: false,
        length_fixed: true,
    }
}

#[test]
fn non_moving_buffer_view_uses_descriptor_lookup_and_in_place_degradation() {
    let mut table = ReceiverDescriptorTable::default();
    assert!(
        table
            .materialize_buffer_view(OBJ, test_buffer_view("%data"))
            .is_none()
    );
    assert!(table.contains_buffer_view(OBJ));
    table.buffer_view_mut(OBJ).unwrap().alias = crate::native_value::AliasState::MayAlias;
    let (view_id, view) = table.buffer_views().next().unwrap();
    assert_eq!(view_id, OBJ);
    assert_eq!(view.data_slot, "%data");
    let old = table
        .materialize_buffer_view(OBJ, test_buffer_view("%replacement"))
        .expect("replacement returns the prior payload");
    assert_eq!(old.data_slot, "%data");
    assert_eq!(
        table.buffer_view(OBJ).map(|view| view.data_slot.as_str()),
        Some("%replacement")
    );
    assert!(table.dematerialize_buffer_view(OBJ).is_some());
    assert!(!table.contains_buffer_view(OBJ));
}

#[test]
fn ordinary_loop_descriptor_carries_conditional_array_validation() {
    let mut table = ReceiverDescriptorTable::default();
    assert!(
        table
            .materialize_region_validated_array(
                OBJ,
                ArraySlots {
                    rooted_box_slot: "%region.box".into(),
                    base_handle_slot: "%region.handle".into(),
                    source_root: "%region.source".into()
                },
                ReceiverArrayValidationKind::Numeric,
                "%region.valid".into(),
                &[RegionEnder::BackEdgePoll],
            )
            .expect("the poll is covered by the refresh recipe")
    );

    let expected = ReceiverArrayAccess {
        valid_i1: "%region.valid".into(),
        base_handle_slot: "%region.handle".into(),
    };
    assert_eq!(table.array_access(OBJ, false), Some(expected.clone()));
    assert_eq!(table.array_access(OBJ, true), Some(expected));
    assert_eq!(
        table.poll_refreshes().unwrap(),
        vec![ReceiverPollRefresh {
            rooted_box_slot: "%region.box".into(),
            base_handle_slot: "%region.handle".into(),
            source_root: "%region.source".into(),
        }]
    );
}

#[test]
fn plain_validation_cannot_serve_a_numeric_read() {
    let mut table = ReceiverDescriptorTable::default();
    table
        .materialize_region_validated_array(
            OBJ,
            ArraySlots {
                rooted_box_slot: "%box".into(),
                base_handle_slot: "%handle".into(),
                source_root: "%source".into(),
            },
            ReceiverArrayValidationKind::Plain,
            "%valid".into(),
            &[],
        )
        .unwrap();
    assert!(table.array_access(OBJ, false).is_some());
    assert_eq!(table.array_access(OBJ, true), None);
}

#[test]
fn ordinary_loop_descriptor_is_not_installed_across_a_call() {
    let mut table = ReceiverDescriptorTable::default();
    let violation = table
        .materialize_region_validated_array(
            OBJ,
            ArraySlots {
                rooted_box_slot: "%box".into(),
                base_handle_slot: "%handle".into(),
                source_root: "%source".into(),
            },
            ReceiverArrayValidationKind::Numeric,
            "%valid".into(),
            &[RegionEnder::CollectingCall],
        )
        .expect_err("a call can move and mutate the receiver");
    assert_eq!(violation.ender, RegionEnder::CollectingCall);
    assert!(!table.contains(OBJ));
}

#[test]
fn trusting_an_operation_does_not_trust_its_effectful_children() {
    let read = Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(num(OBJ)),
        index: Box::new(call(vec![])),
    };
    let ordinary = region_enders_in_stmts(&[Stmt::Expr(read.clone())], &[], &stub_inert);
    assert_eq!(
        ordinary,
        vec![RegionEnder::CollectingCall, RegionEnder::CollectingCall]
    );

    let trusted = region_enders_in_stmts_with_trusted_operations(
        &[Stmt::Expr(read)],
        &[],
        &stub_inert,
        &|expr| matches!(expr, Expr::IndexGet { .. }),
    );
    assert_eq!(trusted, vec![RegionEnder::CollectingCall]);
}

/// A cached address dies at a call no matter how the table scopes itself —
/// scoping is not a substitute for the region being call-free.
#[test]
fn a_cached_address_dies_at_a_collecting_call_under_every_boundary() {
    for boundary in [
        FactBoundary::ScopeId,
        FactBoundary::DynamicExtent,
        FactBoundary::InPlaceDegradation,
        FactBoundary::PollRefresh,
        FactBoundary::Never,
    ] {
        let d = desc("hypothetical", ReceiverClaim::Address, boundary, true);
        assert!(
            boundary_admits(&d, RegionEnder::CollectingCall).is_err(),
            "{boundary:?} must not license a cached address across a call"
        );
    }
}

/// Phase 4 closes the phase-1 finding for buffer views: their descriptor now
/// states that the pointed-to allocation is non-moving. Safepoints and unwind
/// cannot stale that address; assignment, backing replacement, disposal and
/// alias escape still degrade or remove the payload through table APIs.
#[test]
fn a_non_moving_address_survives_every_relocation_boundary() {
    for ender in ALL_ENDERS {
        assert!(boundary_admits(&buffer_view_desc(), ender).is_ok());
    }

    assert!(boundary_admits(&poll_refreshed_receiver_desc(), RegionEnder::UnwindEdge).is_ok());
}

/// An unwind edge diverts control; it does not fall through. That is why a
/// read-only cache is unharmed by it while a loop-carried accumulator written
/// back at region exit is not — the unwind edge skips the exit block. #9185.
#[test]
fn the_unwind_edge_is_the_only_non_fallthrough_ender() {
    for e in ALL_ENDERS {
        assert_eq!(
            e.is_fallthrough(),
            e != RegionEnder::UnwindEdge,
            "{e:?} misclassified"
        );
    }
}

/// A representation claim survives relocation but not arbitrary user code:
/// the object stays where the poll left it, but a callee can convert its
/// storage.
#[test]
fn a_representation_claim_survives_the_poll_but_not_user_code() {
    let d = packed_f64_desc();
    assert!(boundary_admits(&d, RegionEnder::BackEdgePoll).is_ok());
    for e in [
        RegionEnder::CollectingCall,
        RegionEnder::AllocatingOperation,
        RegionEnder::Coercion,
        RegionEnder::Suspension,
        RegionEnder::Unmodelled,
    ] {
        assert!(
            boundary_admits(&d, e).is_err(),
            "{e:?} can reach user code that changes the receiver's storage kind"
        );
    }
}

/// The catch-all must behave as a relocation point, or adding an HIR variant
/// silently widens every region.
#[test]
fn an_unmodelled_expression_is_a_relocation_point() {
    for d in [poll_refreshed_receiver_desc(), packed_f64_desc()] {
        assert!(boundary_admits(&d, RegionEnder::Unmodelled).is_err());
    }
    // ...but it still does not disturb a value claim.
    assert!(boundary_admits(&cached_length_desc(), RegionEnder::Unmodelled).is_ok());
}

// ---------------------------------------------------------------------------
// The walker.
// ---------------------------------------------------------------------------

#[test]
fn constants_reads_and_non_coercing_operators_are_not_enders() {
    let body = vec![
        Stmt::Expr(Expr::Number(1.0)),
        Stmt::Expr(num(NUM)),
        // `===` never coerces, so it stays open to operands of any type.
        Stmt::Expr(Expr::Compare {
            byte_offset: 0,
            op: CompareOp::Eq,
            left: Box::new(num(OBJ)),
            right: Box::new(Expr::Null),
        }),
        // `!x` is ToBoolean; `typeof x` reads a tag.
        Stmt::Expr(Expr::Unary {
            op: UnaryOp::Not,
            operand: Box::new(num(OBJ)),
        }),
        Stmt::Expr(Expr::TypeOf(Box::new(num(OBJ)))),
    ];
    assert!(enders(&body).is_empty(), "got {:?}", enders(&body));
}

#[test]
fn typed_array_element_access_is_not_an_ender() {
    let named = [Stmt::Expr(Expr::BufferIndexSet {
        element_offset: 0,
        buffer: Box::new(num(OBJ)),
        index: Box::new(Expr::Undefined),
        value: Box::new(Expr::Number(0.0)),
    })];
    assert_eq!(enders(&named), vec![RegionEnder::Unmodelled]);
    // A fixed-layout numeric load, and a store into a buffer that never grows.
    let body = vec![
        Stmt::Expr(Expr::Uint8ArrayGet {
            element_offset: 0,
            array: Box::new(num(OBJ)),
            index: Box::new(num(NUM)),
        }),
        Stmt::Expr(Expr::BufferIndexSet {
            element_offset: 0,
            buffer: Box::new(num(OBJ)),
            index: Box::new(num(NUM)),
            value: Box::new(Expr::Number(0.0)),
        }),
    ];
    assert!(enders(&body).is_empty(), "got {:?}", enders(&body));
}

/// `is_inert` is consulted on the WHOLE coercing node, not per operand — the
/// #6975 hole. `a < b` over two plain locals recurses clean while the
/// comparison itself can dispatch to a user `valueOf`.
#[test]
fn coercion_is_an_ender_exactly_when_the_node_is_not_proven_inert() {
    let proven = vec![Stmt::Expr(add(num(NUM), num(NUM2)))];
    assert!(
        enders(&proven).is_empty(),
        "proven-primitive operands: no ender"
    );

    let unproven = vec![Stmt::Expr(add(num(NUM), num(OBJ)))];
    assert_eq!(enders(&unproven), vec![RegionEnder::Coercion]);

    // `x++` on an unproven local coerces too.
    let update = vec![Stmt::Expr(Expr::Update {
        id: OBJ,
        op: UpdateOp::Increment,
        prefix: false,
    })];
    assert_eq!(enders(&update), vec![RegionEnder::Coercion]);

    // Re-run the passing shape under a predicate that proves nothing, so the
    // clean answer above is attributable to the operand proof and not to the
    // shape being unreachable.
    let nothing_inert = region_enders_in_stmts(&proven, &[], &|_| false);
    assert_eq!(nothing_inert, vec![RegionEnder::Coercion]);
}

/// Deliberate divergence from `collectors::safepoint_sites`, which does not
/// count reads. Its consumer wants a spill estimate and over-counting reads
/// would over-spill a read-heavy loop. A region model has the opposite
/// obligation: a `PropertyGet` can reach an accessor, an `IndexGet` a proxy
/// trap, and missing either licenses a stale cached address.
#[test]
fn generic_property_and_index_reads_are_enders() {
    let get = vec![Stmt::Expr(Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(num(OBJ)),
        property: "x".to_string(),
        byte_offset: 0,
    })];
    assert_eq!(get.len(), 1);
    assert!(has(&get, RegionEnder::CollectingCall));

    let idx = vec![Stmt::Expr(Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(num(OBJ)),
        index: Box::new(num(NUM)),
    })];
    assert!(has(&idx, RegionEnder::CollectingCall));
}

/// Allocating a closure allocates. The first draft of the model let this
/// through its `_ => None` catch-all.
#[test]
fn closure_allocation_is_an_ender_and_its_body_is_not_descended_into() {
    let body = vec![Stmt::Expr(closure(vec![Stmt::Expr(call(vec![]))]))];
    let got = enders(&body);
    // The closure allocation itself, and nothing from its body: a nested
    // closure is its own frame with its own regions.
    assert_eq!(got, vec![RegionEnder::AllocatingOperation], "got {got:?}");
}

#[test]
fn expression_enders_follow_execution_order() {
    let body = vec![Stmt::Expr(call(vec![closure(vec![])]))];
    assert_eq!(
        enders(&body),
        vec![
            RegionEnder::AllocatingOperation,
            RegionEnder::CollectingCall,
        ],
        "the argument closure is allocated before the parent call executes"
    );
}

#[test]
fn loop_enders_follow_body_then_update_order() {
    let body_call = Stmt::Expr(call(vec![]));
    let update_alloc = Expr::Array(vec![], None);
    let for_loop = vec![Stmt::For {
        init: None,
        condition: None,
        update: Some(update_alloc.clone()),
        body: vec![body_call.clone()],
    }];
    assert_eq!(
        enders(&for_loop),
        vec![
            RegionEnder::CollectingCall,
            RegionEnder::AllocatingOperation,
            RegionEnder::BackEdgePoll,
        ]
    );

    let do_while = vec![Stmt::DoWhile {
        body: vec![body_call],
        condition: update_alloc,
    }];
    assert_eq!(
        enders(&do_while),
        vec![
            RegionEnder::CollectingCall,
            RegionEnder::AllocatingOperation,
            RegionEnder::BackEdgePoll,
        ]
    );
}

#[test]
fn throw_and_try_contribute_an_unwind_edge() {
    let thrown = vec![Stmt::Throw(Expr::Number(1.0))];
    assert!(has(&thrown, RegionEnder::UnwindEdge));

    let tried = vec![Stmt::Try {
        byte_offset: 0,
        body: vec![Stmt::Expr(num(NUM))],
        catch: Some(CatchClause {
            param: None,
            body: vec![Stmt::Expr(num(NUM))],
        }),
        finally: None,
        forof_completion: None,
    }];
    assert!(
        has(&tried, RegionEnder::UnwindEdge),
        "every statement in a try body may divert to the handler"
    );
}

#[test]
fn every_loop_contributes_a_back_edge_poll_including_a_nested_one() {
    let inner = Stmt::While {
        condition: Expr::Bool(true),
        body: vec![Stmt::Expr(num(NUM))],
    };
    let outer = vec![Stmt::While {
        condition: Expr::Bool(true),
        body: vec![inner],
    }];
    let polls = enders(&outer)
        .iter()
        .filter(|e| **e == RegionEnder::BackEdgePoll)
        .count();
    assert_eq!(
        polls, 2,
        "an inner loop's poll is a relocation point for the enclosing region too — \
         which is why the armed-poll refresh reloads every active receiver cache, \
         not just the innermost scope's"
    );
}

// ---------------------------------------------------------------------------
// The equivalence lint.
// ---------------------------------------------------------------------------

/// Bodies spanning both answers, shared with `loop_purity`'s vocabulary.
fn battery() -> Vec<(&'static str, Vec<Stmt>)> {
    vec![
        ("empty", vec![]),
        ("constant", vec![Stmt::Expr(Expr::Number(1.0))]),
        ("local read", vec![Stmt::Expr(num(NUM))]),
        (
            "proven-primitive arithmetic",
            vec![Stmt::Expr(add(num(NUM), num(NUM2)))],
        ),
        (
            "proven-primitive comparison",
            vec![Stmt::Expr(lt(num(NUM), num(NUM2)))],
        ),
        (
            "typed-array copy",
            vec![Stmt::Expr(Expr::Uint8ArraySet {
                element_offset: 0,
                array: Box::new(num(OBJ)),
                index: Box::new(num(NUM)),
                value: Box::new(Expr::Uint8ArrayGet {
                    element_offset: 0,
                    array: Box::new(num(OBJ)),
                    index: Box::new(num(NUM2)),
                }),
            })],
        ),
        (
            "strict equality on an object",
            vec![Stmt::Expr(Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Eq,
                left: Box::new(num(OBJ)),
                right: Box::new(Expr::Null),
            })],
        ),
        (
            "c1: Math.max over proven numbers",
            vec![Stmt::Expr(Expr::MathMax(vec![num(NUM), num(NUM2)]))],
        ),
        (
            "c1: Math.abs inside proven arithmetic",
            vec![Stmt::Expr(add(
                num(NUM),
                Expr::MathAbs(Box::new(num(NUM2))),
            ))],
        ),
        (
            "c1: a conditional of primitives under +",
            vec![Stmt::Expr(add(
                num(NUM),
                Expr::Conditional {
                    byte_offset: 0,
                    condition: Box::new(lt(num(NUM), num(NUM2))),
                    then_expr: Box::new(Expr::Integer(1)),
                    else_expr: Box::new(Expr::Integer(-1)),
                },
            ))],
        ),
        (
            "c1: Math.abs over an object",
            vec![Stmt::Expr(Expr::MathAbs(Box::new(num(OBJ))))],
        ),
        (
            "c1: Math.round calls the runtime",
            vec![Stmt::Expr(Expr::MathRound(Box::new(num(NUM))))],
        ),
        (
            "c1: a conditional with an object arm under +",
            vec![Stmt::Expr(add(
                num(NUM),
                Expr::Conditional {
                    byte_offset: 0,
                    condition: Box::new(lt(num(NUM), num(NUM2))),
                    then_expr: Box::new(num(OBJ)),
                    else_expr: Box::new(Expr::Integer(1)),
                },
            ))],
        ),
        ("a call", vec![Stmt::Expr(call(vec![]))]),
        (
            "coercion over an unproven operand",
            vec![Stmt::Expr(add(num(NUM), num(OBJ)))],
        ),
        (
            "object literal",
            vec![Stmt::Expr(Expr::Object(vec![(
                "k".to_string(),
                Expr::Number(1.0),
            )]))],
        ),
        ("array literal", vec![Stmt::Expr(Expr::Array(vec![], None))]),
        ("closure allocation", vec![Stmt::Expr(closure(vec![]))]),
        (
            "generic property read",
            vec![Stmt::Expr(Expr::PropertyGet {
                byte_end: 0,
                object: Box::new(num(OBJ)),
                property: "x".to_string(),
                byte_offset: 0,
            })],
        ),
        (
            "generic index read",
            vec![Stmt::Expr(Expr::index_get_at(
                Box::new(num(OBJ)),
                Box::new(num(NUM)),
                0,
            ))],
        ),
        (
            "generic index write",
            vec![Stmt::Expr(Expr::index_set_at(
                Box::new(num(OBJ)),
                Box::new(num(NUM)),
                Box::new(Expr::Number(1.0)),
                0,
            ))],
        ),
        (
            "conditional over clean operands",
            vec![Stmt::Expr(Expr::Conditional {
                byte_offset: 0,
                condition: Box::new(Expr::Bool(true)),
                then_expr: Box::new(num(NUM)),
                else_expr: Box::new(num(NUM2)),
            })],
        ),
        (
            "if with a call in one arm",
            vec![Stmt::If {
                condition: Expr::Bool(true),
                then_branch: vec![Stmt::Expr(call(vec![]))],
                else_branch: Some(vec![Stmt::Expr(num(NUM))]),
            }],
        ),
        (
            "nested loop, clean body",
            vec![Stmt::While {
                condition: Expr::Bool(true),
                body: vec![Stmt::Expr(add(num(NUM), num(NUM2)))],
            }],
        ),
    ]
}

/// The phase-1 contract: **if the model finds no relocation point other than a
/// back-edge poll, `loop_may_allocate` must also have proven the body
/// alloc-free.**
///
/// The converse is not asserted — `loop_may_allocate` answers `true` for any
/// statement it does not model, which is imprecision, not a collection point.
///
/// This assertion is why the model is written as an allowlist with an
/// `Unmodelled` catch-all rather than as an enumeration of enders. The
/// enumeration version passed every hand-written test above and failed here on
/// three entries: `generic property read`, `generic index read`, and
/// `closure allocation`.
#[test]
fn model_is_no_weaker_than_loop_purity_across_the_battery() {
    let weaker: Vec<&str> = battery()
        .into_iter()
        .filter(|(_, body)| !model_is_no_weaker_than_loop_purity(body, &[], &stub_inert))
        .map(|(name, _)| name)
        .collect();

    assert!(
        weaker.is_empty(),
        "MODEL IS WEAKER THAN loop_may_allocate on {weaker:?}: the model found no \
         relocation point in these bodies, but loop_purity did not prove them \
         alloc-free. Either the model is missing an ender (unsound — it would \
         license believing a cached address across a real collection point) or \
         loop_purity is imprecise there and the exemption belongs in this test \
         with an argument."
    );
}

/// The battery has to contain entries on both sides, or the implication above
/// is vacuously true and proves nothing.
#[test]
fn the_battery_exercises_both_answers() {
    let mut clean = 0;
    let mut dirty = 0;
    for (_, body) in battery() {
        if region_enders_in_stmts(&body, &[], &stub_inert)
            .iter()
            .any(|e| !matches!(e, RegionEnder::BackEdgePoll))
        {
            dirty += 1;
        } else {
            clean += 1;
        }
    }
    assert!(
        clean >= 6,
        "only {clean} clean entries — implication is near-vacuous"
    );
    assert!(dirty >= 6, "only {dirty} dirty entries");
}

// ---------------------------------------------------------------------------
// The fact-table inventory.
//
// Every receiver-keyed fact table on `FnCtx`, transcribed from the code with
// its declaration site. This is the model's contact with reality: the four
// fixtures above are hand-picked, and a model that only agrees with its own
// examples proves nothing.
//
// The `unwind_safe_by` column is the one that matters. Read down it and the
// #9254 thesis is visible without argument: nine tables, six different reasons
// none of which is a boundary the table itself states.
// ---------------------------------------------------------------------------

struct TableRow {
    table: &'static str,
    claim: ReceiverClaim,
    boundary: FactBoundary,
    /// Whether the tier structurally keeps `Stmt::Try` out of the extent in
    /// which the fact is live — by an explicit match arm, by a body shape that
    /// cannot contain one, or by a verified call-free clone.
    excludes_try: bool,
    /// How unwind safety is actually obtained today, in the code's own terms.
    unwind_safe_by: &'static str,
}

fn inventory() -> Vec<TableRow> {
    vec![
        TableRow {
            table: "receiver_descriptors[cached_length]",
            claim: ReceiverClaim::ScalarRelation,
            boundary: FactBoundary::DynamicExtent,
            excludes_try: false,
            unwind_safe_by: "a length is a value; relocation moves the object, not the number",
        },
        TableRow {
            table: "receiver_descriptors[bounded_index]",
            claim: ReceiverClaim::ScalarRelation,
            boundary: FactBoundary::ScopeId,
            excludes_try: false,
            unwind_safe_by: "arithmetic relation; admission walkers descend into Try",
        },
        TableRow {
            table: "bounded_buffer_index_pairs",
            claim: ReceiverClaim::ScalarRelation,
            boundary: FactBoundary::ScopeId,
            excludes_try: false,
            unwind_safe_by: "arithmetic relation over local ids carrying an explicit \
                             BoundsProof; admission walkers descend into Try",
        },
        TableRow {
            table: "guarded_buffer_index_pairs",
            claim: ReceiverClaim::ScalarRelation,
            boundary: FactBoundary::ScopeId,
            excludes_try: false,
            unwind_safe_by: "arithmetic relation carried by a dominating guard",
        },
        TableRow {
            table: "int_range_facts",
            claim: ReceiverClaim::ScalarRelation,
            boundary: FactBoundary::ScopeId,
            excludes_try: false,
            unwind_safe_by: "producer rejects every writer (stmts_mutate_local walks Try); \
                             lexical-order invalidation precedes catch lowering",
        },
        TableRow {
            table: "receiver_descriptors[packed_f64_loop]",
            claim: ReceiverClaim::Representation,
            boundary: FactBoundary::ScopeId,
            excludes_try: true,
            unwind_safe_by: "matcher rejects Stmt::Try outright \
                             (stmt/loops/packed_numeric/body_safety.rs); Throw admitted \
                             only with the #9185 accumulator flush at the throw site",
        },
        TableRow {
            table: "receiver_descriptors[masked_window_array]",
            claim: ReceiverClaim::Representation,
            boundary: FactBoundary::ScopeId,
            excludes_try: true,
            unwind_safe_by: "region admits only scalar statements; ctx.try_depth gates \
                             privatization",
        },
        TableRow {
            table: "string_window_array_facts",
            claim: ReceiverClaim::Representation,
            boundary: FactBoundary::ScopeId,
            excludes_try: true,
            unwind_safe_by: "body must be a single LocalSet, so no handler can exist in extent",
        },
        TableRow {
            table: "element_shape_loop_facts",
            claim: ReceiverClaim::Address,
            boundary: FactBoundary::ScopeId,
            excludes_try: true,
            unwind_safe_by: "matcher rejects handlers; emitted clone is entered only after \
                             contains_gc_unsafe_call proves every block call-free",
        },
        TableRow {
            table: "receiver_descriptors",
            claim: ReceiverClaim::Address,
            boundary: FactBoundary::PollRefresh,
            excludes_try: true,
            unwind_safe_by: "read-only copy whose authority stays in the source root; matcher \
                             forbids receiver reassignment",
        },
        TableRow {
            table: "versioned_indexed_loop_facts",
            claim: ReceiverClaim::Address,
            boundary: FactBoundary::DynamicExtent,
            excludes_try: true,
            unwind_safe_by: "the ONE explicit try_depth == 0 gate in codegen, plus per-iteration \
                             reload from rooted slots in Fingerprints mode",
        },
        TableRow {
            table: "stable_packed_loop_facts",
            claim: ReceiverClaim::Address,
            boundary: FactBoundary::DynamicExtent,
            // stmt_flags has a `_ => {}` catch-all, so Stmt::Try is invisible
            // to the admission scan and the body tail is unconstrained.
            excludes_try: false,
            unwind_safe_by: "EMERGENT: call-free post-scan (ordinary mode) or a dirty bit stored \
                             before every call/invoke (capture/nested modes)",
        },
        TableRow {
            table: "receiver_descriptors[buffer_view]",
            claim: ReceiverClaim::NonMovingAddress,
            boundary: FactBoundary::InPlaceDegradation,
            excludes_try: false,
            unwind_safe_by: "storage kind is non-movable (GC_TYPE_TYPED_ARRAY/BUFFER); the fact \
                             is immutable, not bounded",
        },
        TableRow {
            table: "buffer_data_slots",
            claim: ReceiverClaim::Address,
            boundary: FactBoundary::Never,
            excludes_try: false,
            unwind_safe_by: "never-reassigned binding plus non-movable storage; nothing can make \
                             the fact false",
        },
        TableRow {
            table: "class_keys_slots",
            claim: ReceiverClaim::Address,
            boundary: FactBoundary::Never,
            excludes_try: false,
            unwind_safe_by: "shadow-slot-bound root the collector rewrites in place; every use \
                             reloads per site",
        },
    ]
}

/// The six mechanisms named by #9254 must no longer own independent `FnCtx`
/// fields or lifecycle rules. Their inventory rows now identify payloads of
/// the one descriptor table (the base address/refresh payload keeps the table's
/// unqualified name).
#[test]
fn the_original_six_mechanisms_are_receiver_descriptor_payloads() {
    let migrated = inventory()
        .into_iter()
        .filter(|row| {
            row.table == "receiver_descriptors" || row.table.starts_with("receiver_descriptors[")
        })
        .map(|row| row.table)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        migrated,
        std::collections::BTreeSet::from([
            "receiver_descriptors",
            "receiver_descriptors[bounded_index]",
            "receiver_descriptors[buffer_view]",
            "receiver_descriptors[cached_length]",
            "receiver_descriptors[masked_window_array]",
            "receiver_descriptors[packed_f64_loop]",
        ])
    );
}

/// The inventory, run through the model.
///
/// A flag here is NOT a bug report. It says: *this table's stated boundary
/// does not by itself license its claim across an unwind edge* — the safety
/// comes from somewhere the boundary mechanism cannot express, recorded in
/// `unwind_safe_by`. Phase 4 removes the original proposal's buffer-view row
/// from this set; pinning the remaining expanded-audit rows keeps follow-up
/// migrations honest.
#[test]
fn the_inventory_flags_exactly_the_tables_whose_unwind_safety_is_external() {
    let flagged: Vec<&str> = inventory()
        .iter()
        .filter(|row| {
            let d = ReceiverDescriptor {
                table: row.table,
                receiver: OBJ,
                claim: row.claim,
                boundary: row.boundary,
                excludes_try: row.excludes_try,
            };
            boundary_admits(&d, RegionEnder::UnwindEdge).is_err()
        })
        .map(|row| row.table)
        .collect();

    let with_reasons: Vec<String> = inventory()
        .iter()
        .filter(|row| flagged.contains(&row.table))
        .map(|row| format!("{} <- {}", row.table, row.unwind_safe_by))
        .collect();

    assert_eq!(
        flagged,
        vec![
            // Emergent, per the survey: `stmt_flags` has a `_ => {}` arm, so
            // `Stmt::Try` is invisible to admission and the body tail is
            // unconstrained. Safety rests on a post-hoc call-free scan in one
            // mode and a before-call dirty bit in the others.
            "stable_packed_loop_facts",
            // The remaining immutable-fact tables still rely on a non-moving
            // allocation or a root rewritten in place without stating that
            // property in their boundary contract.
            "buffer_data_slots",
            "class_keys_slots",
        ],
        "the set of tables relying on out-of-band unwind safety changed; if a tier \
         gained or lost a structural guarantee, update the row AND its unwind_safe_by \
         note with the code that changed.\nCurrent reasons:\n  {}",
        with_reasons.join("\n  ")
    );
}

/// Every row must say how its unwind safety is obtained, and a flagged row's
/// note is the whole point of the flag — it names the mechanism that lives
/// outside the boundary vocabulary. An empty note would make the inventory a
/// list of names instead of an argument.
#[test]
fn every_inventory_row_explains_how_its_unwind_safety_is_obtained() {
    for row in inventory() {
        assert!(
            !row.unwind_safe_by.trim().is_empty(),
            "{} has no unwind_safe_by note",
            row.table
        );
        // A claim that names no mechanism cannot be checked against the code
        // later, which is how these notes go stale without anyone noticing.
        assert!(
            row.unwind_safe_by.len() > 20,
            "{}'s note is too terse to check against the code: {:?}",
            row.table,
            row.unwind_safe_by
        );
    }
}

/// Every scalar-relation table must be clean under every ender — if one is
/// ever flagged, the model has confused a value with an address.
#[test]
fn no_scalar_relation_table_is_ever_flagged() {
    for row in inventory()
        .iter()
        .filter(|r| r.claim == ReceiverClaim::ScalarRelation)
    {
        let d = ReceiverDescriptor {
            table: row.table,
            receiver: OBJ,
            claim: row.claim,
            boundary: row.boundary,
            excludes_try: row.excludes_try,
        };
        assert!(
            violations_for(&d, &ALL_ENDERS).is_empty(),
            "{} is a value claim and must survive every relocation point",
            row.table
        );
    }
}

/// The inventory has to cover the declarations that exist. A table added to
/// `FnCtx` without a row here is a table the model has never seen.
#[test]
fn the_inventory_covers_every_claim_kind_and_every_boundary_mechanism() {
    let rows = inventory();
    for claim in [
        ReceiverClaim::ScalarRelation,
        ReceiverClaim::Representation,
        ReceiverClaim::Address,
        ReceiverClaim::NonMovingAddress,
    ] {
        assert!(
            rows.iter().any(|r| r.claim == claim),
            "no inventory row exercises {claim:?}"
        );
    }
    for boundary in [
        FactBoundary::ScopeId,
        FactBoundary::DynamicExtent,
        FactBoundary::InPlaceDegradation,
        FactBoundary::PollRefresh,
        FactBoundary::Never,
    ] {
        assert!(
            rows.iter().any(|r| r.boundary == boundary),
            "no inventory row exercises {boundary:?}"
        );
    }
    assert_eq!(
        rows.len(),
        15,
        "inventory size changed — see FnCtx declarations"
    );
    assert!(
        !rows.iter().any(|r| r.table == "class_field_loop_facts"),
        "the removed class-loop fact table must not remain an active mechanism"
    );
}

#[test]
fn a_number_local_scope_ends_with_its_clone() {
    // 5L: a clone-scoped Number local is visible only while its clone lowers;
    // the slow clone and post-loop code must not see it.
    let mut table = ReceiverDescriptorTable::default();
    table.materialize_number_locals(5, &[NUM]);
    table.materialize_number_locals(6, &[NUM2]);
    table.materialize_number_locals(7, &[]);
    assert!(table.local_is_number_in_scope(NUM));
    assert!(table.local_is_number_in_scope(NUM2));
    assert_eq!(table.dematerialize_scope(6), 0);
    assert!(table.local_is_number_in_scope(NUM));
    assert!(!table.local_is_number_in_scope(NUM2));
    table.dematerialize_scope(5);
    assert!(!table.local_is_number_in_scope(NUM));
}

#[test]
fn a_flow_refined_number_local_joins_and_leaves_its_copy_scope() {
    // 5L: a masked-window fast copy admits a local at its refinement point and
    // withdraws it at the first write it cannot prove Number. Withdrawal from
    // one scope leaves another scope's own proof standing.
    let mut table = ReceiverDescriptorTable::default();
    assert!(table.admit_number_local(9, NUM));
    assert!(!table.admit_number_local(9, NUM));
    assert!(table.local_is_number_in_scope(NUM));
    assert!(table.withdraw_number_local(9, NUM));
    assert!(!table.local_is_number_in_scope(NUM));
    assert!(!table.withdraw_number_local(9, NUM));
    table.materialize_number_locals(5, &[NUM2]);
    assert!(table.admit_number_local(9, NUM2));
    assert!(table.withdraw_number_local(9, NUM2));
    assert!(table.local_is_number_in_scope(NUM2));
    assert!(table.admit_number_local(9, NUM));
    table.dematerialize_scope(9);
    assert!(!table.local_is_number_in_scope(NUM));
}

// ---------------------------------------------------------------------------
// b2: cold-arm descriptors (DESIGN-b2-cold-arm-refresh rev 2, C4).
// ---------------------------------------------------------------------------

fn cold_arm(table: &mut ReceiverDescriptorTable, receiver: u32) -> Result<bool, BoundaryViolation> {
    table.materialize_cold_arm_array(
        receiver,
        ArraySlots {
            rooted_box_slot: format!("%box{receiver}"),
            base_handle_slot: format!("%handle{receiver}"),
            source_root: format!("%source{receiver}"),
        },
        ReceiverArrayValidationKind::Plain,
        format!("%valid{receiver}"),
        &[RegionEnder::ColdArmCall, RegionEnder::BackEdgePoll],
        vec![1, 2],
    )
}

#[test]
fn a_cold_arm_descriptor_survives_its_poll_and_its_cold_arm() {
    let mut table = ReceiverDescriptorTable::default();
    assert!(cold_arm(&mut table, OBJ).expect("both enders are refreshed"));
    // Its address is refreshed at the poll too (`poll_refreshes` no longer
    // panics on a `ColdArmRefresh` entry).
    assert_eq!(table.poll_refreshes().unwrap().len(), 1);
    let recipes = table.cold_arm_refreshes().unwrap();
    assert_eq!(recipes.len(), 1);
    assert_eq!(recipes[0].valid_slot, format!("%valid{OBJ}"));
    assert!(table.cold_arm_access(OBJ).is_some());
    // Phase 3's consumer never reads a cold-arm entry's slot as an SSA i1.
    assert_eq!(table.array_access(OBJ, false), None);
    assert!(table.is_trusted_cold_arm_read(1) && !table.is_trusted_cold_arm_read(3));
}

#[test]
fn a_cold_arm_is_refused_beside_any_receiver_s_cached_length() {
    let mut table = ReceiverDescriptorTable::default();
    assert!(table.materialize_cached_length(NUM2, "%len".into()));
    let v = cold_arm(&mut table, OBJ).expect_err("another array's length is not refreshed");
    assert_eq!(v.ender, RegionEnder::ColdArmCall);
}

#[test]
fn a_cold_arm_is_refused_beside_a_phase_three_address() {
    let mut table = ReceiverDescriptorTable::default();
    table
        .materialize_region_validated_array(
            NUM2,
            ArraySlots {
                rooted_box_slot: "%b".into(),
                base_handle_slot: "%h".into(),
                source_root: "%s".into(),
            },
            ReceiverArrayValidationKind::Numeric,
            "%v".into(),
            &[RegionEnder::BackEdgePoll],
        )
        .unwrap();
    assert!(cold_arm(&mut table, OBJ).is_err());
}

#[test]
fn a_cold_arm_is_refused_inside_a_number_local_scope() {
    let mut table = ReceiverDescriptorTable::default();
    table.materialize_number_locals(7, &[NUM]);
    assert!(cold_arm(&mut table, OBJ).is_err());
}

#[test]
fn a_cold_arm_descriptor_is_refused_across_other_user_code() {
    let mut table = ReceiverDescriptorTable::default();
    for ender in [
        RegionEnder::CollectingCall,
        RegionEnder::UnwindEdge,
        RegionEnder::Coercion,
        RegionEnder::Unmodelled,
    ] {
        let v = table
            .materialize_cold_arm_array(
                OBJ,
                ArraySlots {
                    rooted_box_slot: "%b".into(),
                    base_handle_slot: "%h".into(),
                    source_root: "%s".into(),
                },
                ReceiverArrayValidationKind::Plain,
                "%v".into(),
                &[RegionEnder::ColdArmCall, ender],
                vec![],
            )
            .expect_err("only the poll and the read's own cold arm are refreshed");
        assert_eq!(v.ender, ender);
    }
}

#[test]
fn scalar_and_non_moving_claims_deny_a_cold_arm() {
    for claim in [
        ReceiverClaim::ScalarRelation,
        ReceiverClaim::NonMovingAddress,
    ] {
        let d = ReceiverDescriptor {
            table: "t",
            receiver: OBJ,
            claim,
            boundary: FactBoundary::Never,
            excludes_try: true,
        };
        assert!(boundary_admits(&d, RegionEnder::ColdArmCall).is_err());
        assert!(boundary_admits(&d, RegionEnder::BackEdgePoll).is_ok());
    }
    assert!(RegionEnder::ColdArmCall.may_unwind() && RegionEnder::ColdArmCall.is_fallthrough());
}

/// REVIEW-b2 F8: the classified walk reports a descriptor read as its cold
/// arm where `loop_purity` counts the read as allocating, and keeps the
/// index's own enders (a call in the index stays a `CollectingCall`).
#[test]
fn a_cold_arm_read_is_allocating_in_loop_purity_terms() {
    let read = Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(num(OBJ)),
        index: Box::new(num(NUM)),
    };
    let body = vec![Stmt::Expr(read)];
    let classified = region_enders_in_stmts_classified(&body, &[], &stub_inert, &|e| {
        matches!(e, Expr::IndexGet { .. }).then_some(Some(RegionEnder::ColdArmCall))
    });
    assert_eq!(classified, vec![RegionEnder::ColdArmCall]);
    assert!(crate::loop_purity::loop_may_allocate(
        &body,
        &[],
        &stub_inert
    ));

    let effectful = vec![Stmt::Expr(Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(num(OBJ)),
        index: Box::new(call(vec![])),
    })];
    let classified = region_enders_in_stmts_classified(&effectful, &[], &stub_inert, &|e| {
        matches!(e, Expr::IndexGet { .. }).then_some(Some(RegionEnder::ColdArmCall))
    });
    assert_eq!(
        classified,
        vec![RegionEnder::CollectingCall, RegionEnder::ColdArmCall]
    );
    assert!(!region_enders_in_expr(&call(vec![]), &stub_inert).is_empty());
}

/// c1: the Math intrinsics and the conditional are clean exactly when their
/// operands are proven; every other Math form stays `Unmodelled`.
#[test]
fn c1_math_intrinsics_and_conditionals_end_regions_only_when_unproven() {
    let clean = |e: Expr| enders(&[Stmt::Expr(e)]).is_empty();
    assert!(clean(Expr::MathMin(vec![num(NUM), Expr::Integer(7)])));
    assert!(clean(Expr::MathMax(vec![])));
    assert!(clean(Expr::MathFloor(Box::new(num(NUM)))));
    assert!(!clean(Expr::MathMax(vec![num(NUM), num(OBJ)])));
    assert!(has(
        &[Stmt::Expr(Expr::MathSign(Box::new(num(NUM))))],
        RegionEnder::Unmodelled
    ));
    assert!(has(
        &[Stmt::Expr(Expr::MathMinSpread(Box::new(num(NUM))))],
        RegionEnder::Unmodelled
    ));
    assert!(has(
        &[Stmt::Expr(lt(num(NUM), Expr::MathAbs(Box::new(num(OBJ)))))],
        RegionEnder::Coercion
    ));
}
