//! Public entry points and barrier classification for the `Ptr<Shape>` proof.

use super::*;
use crate::collectors::ptr_shape::ShapeInputs;

pub(crate) use perry_hir::expr_is_shape_barrier;

/// Entry point: collect the shape-proven pointer locals of one lowered region.
/// `not_bigint_locals` feeds the numeric-field proof.
pub(crate) fn collect_shape_proven_ptr_locals(
    stmts: &[Stmt],
    boxed_vars: &HashSet<u32>,
    module_globals: &HashMap<u32, String>,
    classes: &HashMap<String, &Class>,
    module_dispatch: &ModuleDispatchFacts,
    not_bigint_locals: &HashSet<u32>,
    element_facts: &ElementShapeFacts,
) -> HashMap<u32, PtrShapeLocal> {
    collect_shape_proven_ptr_locals_and_element_fields(
        stmts,
        ShapeInputs {
            boxed_vars,
            module_globals,
            classes,
            module_dispatch,
            not_bigint_locals,
            element_facts,
            numeric_param_seeds: &HashSet::new(),
        },
    )
    .exact
}

/// Collect pointer-local facts plus group-wide numeric layouts of proven
/// element arrays, including arrays read only as `A[i].field`.
pub(crate) fn collect_shape_proven_ptr_locals_and_element_fields(
    stmts: &[Stmt],
    ShapeInputs {
        boxed_vars,
        module_globals,
        classes,
        module_dispatch,
        not_bigint_locals,
        element_facts,
        numeric_param_seeds,
    }: ShapeInputs<'_>,
) -> ShapeProof {
    collect_shape_proven_ptr_locals_impl(
        stmts,
        ShapeInputs {
            boxed_vars,
            module_globals,
            classes,
            module_dispatch,
            not_bigint_locals,
            element_facts,
            numeric_param_seeds,
        },
        CollectionPurpose::UnguardedRepresentation,
    )
}

/// Containment facts consumable only beside a live argument-shape guard.
///
/// This differs from the representation proof above in exactly one respect:
/// rule 5's module-wide barrier kill is bypassed. Rules 1-4 still bound every
/// path to the object, and the emitted route still revalidates the live class
/// and ShapeId, so the belt-and-braces module kill is redundant here — but the
/// runtime guard is NOT, and the consumer must keep it.
pub(crate) fn collect_guarded_argument_route_locals(
    stmts: &[Stmt],
    ShapeInputs {
        boxed_vars,
        module_globals,
        classes,
        module_dispatch,
        not_bigint_locals,
        element_facts,
        numeric_param_seeds,
    }: ShapeInputs<'_>,
) -> HashMap<u32, PtrShapeLocal> {
    // This second pass is a proof query, not a guard-free representation
    // selection. Suppress report rows for the broader optimization.
    let _quiet = report::SuppressScope::new();
    let mut facts = collect_shape_proven_ptr_locals_impl(
        stmts,
        ShapeInputs {
            boxed_vars,
            module_globals,
            classes,
            module_dispatch,
            not_bigint_locals,
            element_facts,
            numeric_param_seeds,
        },
        CollectionPurpose::GuardedArgumentRoute,
    )
    .exact;
    // The guarded route consumes class/containment only, never a raw numeric
    // field representation claim.
    for fact in facts.values_mut() {
        fact.numeric_fields.clear();
        fact.report_name = None;
    }
    facts
}
