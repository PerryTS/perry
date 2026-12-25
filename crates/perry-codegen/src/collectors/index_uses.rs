use std::collections::HashSet;

use super::*;

pub fn collect_index_used_locals(stmts: &[perry_hir::Stmt]) -> HashSet<u32> {
    collect_index_used_locals_with(stmts, &std::collections::BTreeSet::new())
}

pub(super) fn collect_index_used_locals_with(
    stmts: &[perry_hir::Stmt],
    numeric_store_keys: &dyn crate::read_log::AskedIds,
) -> HashSet<u32> {
    let mut out = IndexUses {
        ids: HashSet::new(),
        numeric_store_keys,
    };
    walk_index_uses_in_stmts(stmts, &mut out);
    let mut out = out.ids;
    // Issue #435: take the transitive closure backward through writes so
    // that locals which feed an array index via arithmetic are also
    // marked. Image-convolution's `xx → idx → array[idx]` shape relies
    // on this: `idx` is direct-index-used, and `idx = (row + xx) * 3`
    // makes `xx` and `row` transitively index-used. Without the closure, the Let-site
    // i32-shadow gate on `index_used_locals` would lose the chain and force inner-loop
    // arithmetic back into f64. With the closure, pure
    // accumulators that never reach an index (`sum += compute(i)`)
    // stay outside the set, so the gate keeps them off the i32 shadow
    // path — closing #435 while preserving the image_conv perf win.
    propagate_index_used_transitive(stmts, &mut out);
    out
}

/// Locals mentioned by an index expression itself, before walking backward
/// through assignments that produced that value.
///
/// Most representation selectors want the transitive set above. Method-entry
/// guards also need this seed set to distinguish an erased numeric parameter
/// used *as* an index from an arbitrary object whose property merely produces
/// one (`let i = component.meta.id; rows[i]`). Guarding the latter object as if
/// it were a nonnegative integer makes the generated fast path unreachable.
pub fn collect_direct_index_used_locals(stmts: &[perry_hir::Stmt]) -> HashSet<u32> {
    let mut out = IndexUses {
        ids: HashSet::new(),
        numeric_store_keys: &std::collections::BTreeSet::new(),
    };
    walk_index_uses_in_stmts(stmts, &mut out);
    out.ids
}

struct IndexUses<'a> {
    ids: HashSet<u32>,
    numeric_store_keys: &'a dyn crate::read_log::AskedIds,
}

/// Iterate the `Stmt::Let` / `Expr::LocalSet` write graph to a fixed
/// point: when a write target is in `out`, pull every `LocalGet` /
/// `LocalSet` / `Update` id from the rhs into `out` as well. The result
/// is the set of locals whose value transitively flows into an array
/// index expression somewhere in the function.
pub fn propagate_index_used_transitive(stmts: &[perry_hir::Stmt], out: &mut HashSet<u32>) {
    loop {
        let before = out.len();
        absorb_writes_into_index_used(stmts, out);
        if out.len() == before {
            break;
        }
    }
}

pub fn absorb_writes_into_index_used(stmts: &[perry_hir::Stmt], out: &mut HashSet<u32>) {
    use perry_hir::Stmt;
    for s in stmts {
        match s {
            Stmt::Let {
                id,
                init: Some(init),
                ..
            } => {
                if out.contains(id) {
                    collect_ref_ids_in_expr(init, out);
                }
                absorb_writes_in_expr(init, out);
            }
            Stmt::Let { init: None, .. } => {}
            Stmt::Expr(e) | Stmt::Throw(e) => absorb_writes_in_expr(e, out),
            Stmt::Return(opt, _) => {
                if let Some(e) = opt {
                    absorb_writes_in_expr(e, out);
                }
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                absorb_writes_in_expr(condition, out);
                absorb_writes_into_index_used(then_branch, out);
                if let Some(eb) = else_branch {
                    absorb_writes_into_index_used(eb, out);
                }
            }
            Stmt::While { condition, body } => {
                absorb_writes_in_expr(condition, out);
                absorb_writes_into_index_used(body, out);
            }
            Stmt::DoWhile { body, condition } => {
                absorb_writes_into_index_used(body, out);
                absorb_writes_in_expr(condition, out);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(init_stmt) = init {
                    absorb_writes_into_index_used(std::slice::from_ref(init_stmt), out);
                }
                if let Some(cond) = condition {
                    absorb_writes_in_expr(cond, out);
                }
                if let Some(upd) = update {
                    absorb_writes_in_expr(upd, out);
                }
                absorb_writes_into_index_used(body, out);
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                absorb_writes_into_index_used(body, out);
                if let Some(c) = catch {
                    absorb_writes_into_index_used(&c.body, out);
                }
                if let Some(f) = finally {
                    absorb_writes_into_index_used(f, out);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                absorb_writes_in_expr(discriminant, out);
                for c in cases {
                    if let Some(t) = &c.test {
                        absorb_writes_in_expr(t, out);
                    }
                    absorb_writes_into_index_used(&c.body, out);
                }
            }
            Stmt::Labeled { body, .. } => {
                absorb_writes_into_index_used(std::slice::from_ref(body.as_ref()), out);
            }
            _ => {}
        }
    }
}

pub fn absorb_writes_in_expr(e: &perry_hir::Expr, out: &mut HashSet<u32>) {
    // Find every `LocalSet(id, value)` reachable from `e`. When `id` is
    // in `out`, pull every ref id from `value`. For arithmetic /
    // structural variants we recurse into sub-expressions so that
    // writes nested inside Binary / Conditional / Call / etc. are still
    // visited.
    let mut writes: Vec<(u32, &perry_hir::Expr)> = Vec::new();
    collect_localsets_in_expr_for_propagate(e, &mut writes);
    for (id, value) in &writes {
        if out.contains(id) {
            collect_ref_ids_in_expr(value, out);
        }
    }
}

pub fn collect_localsets_in_expr_for_propagate<'a>(
    e: &'a perry_hir::Expr,
    out: &mut Vec<(u32, &'a perry_hir::Expr)>,
) {
    use perry_hir::Expr;
    match e {
        Expr::LocalSet(id, value) => {
            out.push((*id, value));
            collect_localsets_in_expr_for_propagate(value, out);
        }
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. } => {
            collect_localsets_in_expr_for_propagate(left, out);
            collect_localsets_in_expr_for_propagate(right, out);
        }
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            collect_localsets_in_expr_for_propagate(condition, out);
            collect_localsets_in_expr_for_propagate(then_expr, out);
            collect_localsets_in_expr_for_propagate(else_expr, out);
        }
        Expr::Unary { operand, .. }
        | Expr::Void(operand)
        | Expr::TypeOf(operand)
        | Expr::Await(operand, _)
        | Expr::Delete(operand)
        | Expr::StringCoerce(operand)
        | Expr::TemplateStringCoerce(operand)
        | Expr::ObjectCoerce(operand)
        | Expr::BooleanCoerce(operand)
        | Expr::NumberCoerce(operand)
        | Expr::IsFinite(operand)
        | Expr::IsNaN(operand) => collect_localsets_in_expr_for_propagate(operand, out),
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            collect_localsets_in_expr_for_propagate(callee, out);
            for a in args {
                collect_localsets_in_expr_for_propagate(a, out);
            }
        }
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            collect_localsets_in_expr_for_propagate(object, out);
            collect_localsets_in_expr_for_propagate(index, out);
        }
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => {
            collect_localsets_in_expr_for_propagate(object, out);
            collect_localsets_in_expr_for_propagate(index, out);
            collect_localsets_in_expr_for_propagate(value, out);
        }
        // Any HIR variant we don't explicitly recurse into is treated
        // as a leaf — a missed nested `LocalSet` only loses the
        // i32-shadow optimization for that one chain (correctness is
        // unaffected because the gate is conservative-OFF).
        _ => {}
    }
}

fn walk_index_uses_in_stmts(stmts: &[perry_hir::Stmt], out: &mut IndexUses<'_>) {
    use perry_hir::Stmt;
    for s in stmts {
        match s {
            Stmt::Expr(e) | Stmt::Throw(e) => walk_index_uses_in_expr(e, out),
            Stmt::Return(opt, _) => {
                if let Some(e) = opt {
                    walk_index_uses_in_expr(e, out);
                }
            }
            Stmt::Let { init, .. } => {
                if let Some(e) = init {
                    walk_index_uses_in_expr(e, out);
                }
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                walk_index_uses_in_expr(condition, out);
                walk_index_uses_in_stmts(then_branch, out);
                if let Some(eb) = else_branch {
                    walk_index_uses_in_stmts(eb, out);
                }
            }
            Stmt::While { condition, body } => {
                walk_index_uses_in_expr(condition, out);
                walk_index_uses_in_stmts(body, out);
            }
            Stmt::DoWhile { body, condition } => {
                walk_index_uses_in_stmts(body, out);
                walk_index_uses_in_expr(condition, out);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    walk_index_uses_in_stmts(std::slice::from_ref(i), out);
                }
                if let Some(c) = condition {
                    walk_index_uses_in_expr(c, out);
                }
                if let Some(u) = update {
                    walk_index_uses_in_expr(u, out);
                }
                walk_index_uses_in_stmts(body, out);
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                walk_index_uses_in_stmts(body, out);
                if let Some(c) = catch {
                    walk_index_uses_in_stmts(&c.body, out);
                }
                if let Some(f) = finally {
                    walk_index_uses_in_stmts(f, out);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                walk_index_uses_in_expr(discriminant, out);
                for c in cases {
                    if let Some(t) = &c.test {
                        walk_index_uses_in_expr(t, out);
                    }
                    walk_index_uses_in_stmts(&c.body, out);
                }
            }
            Stmt::Labeled { body, .. } => {
                walk_index_uses_in_stmts(std::slice::from_ref(body.as_ref()), out);
            }
            _ => {}
        }
    }
}

fn walk_index_uses_in_expr(e: &perry_hir::Expr, out: &mut IndexUses<'_>) {
    use perry_hir::{ArrayElement, CallArg, Expr};
    // For the `index` field of an index-using variant we need EVERY local
    // referenced anywhere inside the subtree, so dispatch to the existing
    // `collect_ref_ids_in_expr` walker (which already walks `LocalGet` /
    // `LocalSet` / `Update` and inserts their ids).
    let collect_index_refs = |idx: &Expr, out: &mut IndexUses<'_>| {
        collect_ref_ids_in_expr(idx, &mut out.ids);
    };

    match e {
        // --- index-using variants: mark locals in `index` subtree ---
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            collect_index_refs(index, out);
            walk_index_uses_in_expr(object, out);
            walk_index_uses_in_expr(index, out);
        }
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => {
            collect_index_refs(index, out);
            walk_index_uses_in_expr(object, out);
            walk_index_uses_in_expr(index, out);
            walk_index_uses_in_expr(value, out);
        }
        Expr::IndexUpdate { object, index, .. } => {
            collect_index_refs(index, out);
            walk_index_uses_in_expr(object, out);
            walk_index_uses_in_expr(index, out);
        }
        Expr::BufferIndexGet { buffer, index, .. } => {
            collect_index_refs(index, out);
            walk_index_uses_in_expr(buffer, out);
            walk_index_uses_in_expr(index, out);
        }
        Expr::BufferIndexSet {
            buffer,
            index,
            value,
            ..
        } => {
            collect_index_refs(index, out);
            // #436: only an element store clamps the value to a byte.
            // A setter or own data property sees the full RHS.
            if numeric_store(e, index, out.numeric_store_keys) {
                collect_index_refs(value, out);
            }
            walk_index_uses_in_expr(buffer, out);
            walk_index_uses_in_expr(index, out);
            walk_index_uses_in_expr(value, out);
        }
        Expr::Uint8ArrayGet { array, index, .. } => {
            collect_index_refs(index, out);
            walk_index_uses_in_expr(array, out);
            walk_index_uses_in_expr(index, out);
        }
        Expr::Uint8ArraySet {
            array,
            index,
            value,
            ..
        } => {
            collect_index_refs(index, out);
            if numeric_store(e, index, out.numeric_store_keys) {
                collect_index_refs(value, out);
            }
            walk_index_uses_in_expr(array, out);
            walk_index_uses_in_expr(index, out);
            walk_index_uses_in_expr(value, out);
        }
        Expr::ArrayAt { array, index } => {
            collect_index_refs(index, out);
            walk_index_uses_in_expr(array, out);
            walk_index_uses_in_expr(index, out);
        }
        Expr::ArrayWith {
            array,
            index,
            value,
        } => {
            collect_index_refs(index, out);
            walk_index_uses_in_expr(array, out);
            walk_index_uses_in_expr(index, out);
            walk_index_uses_in_expr(value, out);
        }
        Expr::StringAt { string, index } => {
            collect_index_refs(index, out);
            walk_index_uses_in_expr(string, out);
            walk_index_uses_in_expr(index, out);
        }
        Expr::StringCodePointAt { string, index } => {
            collect_index_refs(index, out);
            walk_index_uses_in_expr(string, out);
            walk_index_uses_in_expr(index, out);
        }

        // --- pass-through structural traversal ---
        Expr::LocalGet(_) | Expr::Update { .. } => {}
        Expr::LocalSet(_, value) => walk_index_uses_in_expr(value, out),
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. } => {
            walk_index_uses_in_expr(left, out);
            walk_index_uses_in_expr(right, out);
        }
        Expr::Unary { operand, .. }
        | Expr::Void(operand)
        | Expr::TypeOf(operand)
        | Expr::Await(operand, _)
        | Expr::Delete(operand)
        | Expr::StringCoerce(operand)
        | Expr::TemplateStringCoerce(operand)
        | Expr::ObjectCoerce(operand)
        | Expr::BooleanCoerce(operand)
        | Expr::NumberCoerce(operand) => {
            walk_index_uses_in_expr(operand, out);
        }
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            walk_index_uses_in_expr(condition, out);
            walk_index_uses_in_expr(then_expr, out);
            walk_index_uses_in_expr(else_expr, out);
        }
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            walk_index_uses_in_expr(callee, out);
            for a in args {
                walk_index_uses_in_expr(a, out);
            }
        }
        Expr::CallSpread { callee, args, .. } => {
            walk_index_uses_in_expr(callee, out);
            for a in args {
                match a {
                    CallArg::Expr(e) | CallArg::Spread(e) => walk_index_uses_in_expr(e, out),
                }
            }
        }
        Expr::NativeMethodCall { object, args, .. } => {
            if let Some(o) = object {
                walk_index_uses_in_expr(o, out);
            }
            for a in args {
                walk_index_uses_in_expr(a, out);
            }
        }
        Expr::PropertyGet { object, .. } => walk_index_uses_in_expr(object, out),
        Expr::PropertySet { object, value, .. } => {
            walk_index_uses_in_expr(object, out);
            walk_index_uses_in_expr(value, out);
        }
        Expr::PropertyUpdate { object, .. } => walk_index_uses_in_expr(object, out),
        Expr::Array(elements, _) => {
            for el in elements {
                walk_index_uses_in_expr(el, out);
            }
        }
        Expr::ArraySpread(elements) => {
            for el in elements {
                match el {
                    ArrayElement::Expr(e) | ArrayElement::Spread(e) => {
                        walk_index_uses_in_expr(e, out);
                    }
                    ArrayElement::Hole => {}
                }
            }
        }
        Expr::Object(props) => {
            for (_, v) in props {
                walk_index_uses_in_expr(v, out);
            }
        }
        Expr::ObjectSpread { parts } => {
            for e in parts.iter().flatten() {
                walk_index_uses_in_expr(e, out);
            }
        }
        Expr::Sequence(es) => {
            for e in es {
                walk_index_uses_in_expr(e, out);
            }
        }
        Expr::New { args, .. } => {
            for a in args {
                walk_index_uses_in_expr(a, out);
            }
        }
        // (#6299) `arr[i] = v` does NOT always lower to `IndexSet`: when the
        // receiver isn't a statically-known local array — e.g. it arrived as a
        // function's return value — the lowerer emits the spec-compliant
        // `PutValue` form instead. Its `key` IS the array index, so it must be
        // seeded exactly like `IndexSet`'s `index`; the stored `value` subtree
        // also holds the matching `arr[i]` read.
        //
        // This arm keeps the loop counter in `index_used_locals`: its i32 shadow slot enables the
        // guarded numeric array-index fast path for every `arr[i]` in the loop (6.8x).
        Expr::PutValueSet {
            target,
            key,
            value,
            receiver,
            ..
        } => {
            collect_index_refs(key, out);
            walk_index_uses_in_expr(target, out);
            walk_index_uses_in_expr(key, out);
            walk_index_uses_in_expr(value, out);
            walk_index_uses_in_expr(receiver, out);
        }
        // Closure bodies are intentionally NOT walked: a captured local can't
        // use the i32 slot anyway (boxed captures route through
        // `js_box_get`/`js_box_set` and non-boxed ones through
        // `js_closure_get_capture_bits`), so marking them as index-used would
        // have no effect at the Let-site emission gate. This arm precedes the
        // catch-all below, so the generic walker never descends into a closure.
        Expr::Closure { .. } => {}
        // Everything else: recurse structurally via the centralized walker
        // (same contract as `collect_ref_ids_in_expr`). Only the explicit
        // index-using arms above ever *mark* a local, so a total walk cannot
        // widen the set beyond "locals that flow into an array index" — it just
        // stops a variant that merely *wraps* an index use (as `PutValueSet`
        // did) from silently hiding the whole subtree. The old `_ => {}` made
        // every unlisted variant an opaque wall, which is what let #6299 hide
        // in plain sight.
        _ => {
            perry_hir::walker::walk_expr_children(e, &mut |sub| {
                walk_index_uses_in_expr(sub, out);
            });
        }
    }
}

pub(super) fn numeric_store(
    e: &perry_hir::Expr,
    key: &perry_hir::Expr,
    numeric_store_keys: &dyn crate::read_log::AskedIds,
) -> bool {
    let offset = match e {
        perry_hir::Expr::PutValueSet { element_offset, .. } => *element_offset,
        _ => crate::expr::ta_element_read::element_offset_of(e),
    };
    matches!(
        key,
        perry_hir::Expr::Number(_) | perry_hir::Expr::Integer(_)
    ) || numeric_store_keys.contains(&offset)
}

#[test]
fn typed_store_named_value_is_not_an_index_demand() {
    use perry_hir::{Expr, Stmt};
    let body = [Stmt::Expr(Expr::Uint8ArraySet {
        array: Box::new(Expr::LocalGet(1)),
        index: Box::new(Expr::LocalGet(2)),
        value: Box::new(Expr::LocalGet(3)),
        element_offset: 42,
    })];
    assert_eq!(collect_index_used_locals(&body), HashSet::from([2]));
    assert_eq!(
        collect_index_used_locals_with(&body, &std::collections::BTreeSet::from([42])),
        HashSet::from([2, 3])
    );
}
