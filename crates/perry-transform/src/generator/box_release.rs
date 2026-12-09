//! Terminal lifecycle markers for lowered async activations.
//!
//! Body locals are movable GC cells, traced through generated frames and
//! state-machine closure captures. `ReleaseBoxes` retains the legacy terminal
//! ABI that completes the activation's generation token; it no longer clears,
//! deregisters, or recycles individual cells. Escaped closures keep their own
//! cells alive through ordinary GC edges, and unreachable cycles are collected.

use perry_hir::ir::*;
use perry_hir::types::LocalId;

/// Preserve the terminal activation marker for the compiler-private controls
/// and body locals. Runtime release calls update only the lifecycle token.
pub(crate) fn build_box_release_stmts(ids: &[LocalId]) -> Vec<Stmt> {
    if ids.is_empty() {
        return Vec::new();
    }
    vec![Stmt::ReleaseBoxes(ids.to_vec())]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local_get(id: LocalId) -> Expr {
        Expr::LocalGet(id)
    }

    fn closure(body: Vec<Stmt>, captures: Vec<LocalId>) -> Expr {
        Expr::Closure {
            type_params: Vec::new(),
            byte_offset: 0,
            func_id: 900,
            params: Vec::new(),
            return_type: perry_hir::types::Type::Any,
            body,
            captures,
            mutable_captures: Vec::new(),
            captures_this: false,
            captures_new_target: false,
            construct_only: false,
            enclosing_class: None,
            is_arrow: true,
            is_strict: false,
            is_async: false,
            is_generator: false,
        }
    }

    // ── End-to-end: the transform emits the complete terminal release set ──

    fn async_module(body: Vec<Stmt>) -> Module {
        let f = Function {
            byte_offset: 0,
            id: 1,
            name: "f".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: perry_hir::types::Type::Any,
            body,
            is_strict: true,
            is_async: true,
            is_generator: false,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        };
        let mut m = Module::new("t");
        m.functions.push(f);
        m
    }

    fn run_async_pipeline(m: &mut Module) {
        crate::async_to_generator::transform_async_to_generator(m);
        crate::generator::transform_generators(m);
    }

    /// Count how many `Stmt::ReleaseBoxes` lists name `id`, anywhere in a
    /// body, including inside closures (the releases live in the step
    /// closure's terminal arms).
    fn count_release_stores(stmts: &[Stmt], id: LocalId) -> usize {
        let mut n = 0;
        fn walk_stmts(stmts: &[Stmt], id: LocalId, n: &mut usize) {
            for s in stmts {
                match s {
                    Stmt::ReleaseBoxes(ids) if ids.contains(&id) => {
                        *n += 1;
                    }
                    _ => {}
                }
                let mut sub: Vec<&Expr> = Vec::new();
                collect_stmt_exprs(s, &mut sub);
                for e in sub {
                    walk_expr(e, id, n);
                }
                for body in stmt_child_bodies(s) {
                    walk_stmts(body, id, n);
                }
            }
        }
        fn walk_expr(e: &Expr, id: LocalId, n: &mut usize) {
            if let Expr::Closure { body, .. } = e {
                walk_stmts(body, id, n);
            }
            perry_hir::walker::walk_expr_children(e, &mut |c| walk_expr(c, id, n));
        }
        fn collect_stmt_exprs<'a>(s: &'a Stmt, out: &mut Vec<&'a Expr>) {
            match s {
                Stmt::Let { init: Some(e), .. }
                | Stmt::Expr(e)
                | Stmt::Throw(e)
                | Stmt::Return(Some(e), _) => out.push(e),
                Stmt::If { condition, .. } => out.push(condition),
                Stmt::While { condition, .. } | Stmt::DoWhile { condition, .. } => {
                    out.push(condition)
                }
                Stmt::For {
                    condition, update, ..
                } => {
                    if let Some(c) = condition {
                        out.push(c);
                    }
                    if let Some(u) = update {
                        out.push(u);
                    }
                }
                Stmt::Switch { discriminant, .. } => out.push(discriminant),
                _ => {}
            }
        }
        fn stmt_child_bodies(s: &Stmt) -> Vec<&[Stmt]> {
            match s {
                Stmt::If {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    let mut v: Vec<&[Stmt]> = vec![then_branch.as_slice()];
                    if let Some(eb) = else_branch {
                        v.push(eb.as_slice());
                    }
                    v
                }
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                    vec![body.as_slice()]
                }
                Stmt::Try {
                    body,
                    catch,
                    finally,
                    ..
                } => {
                    let mut v: Vec<&[Stmt]> = vec![body.as_slice()];
                    if let Some(c) = catch {
                        v.push(c.body.as_slice());
                    }
                    if let Some(f) = finally {
                        v.push(f.as_slice());
                    }
                    v
                }
                Stmt::Switch { cases, .. } => cases.iter().map(|c| c.body.as_slice()).collect(),
                Stmt::Labeled { body, .. } => vec![std::slice::from_ref(body.as_ref())],
                _ => Vec::new(),
            }
        }
        walk_stmts(stmts, id, &mut n);
        n
    }

    fn awaited_let(id: LocalId) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: "v".into(),
            ty: perry_hir::types::Type::Any,
            mutable: false,
            init: Some(Expr::Await(Box::new(Expr::Integer(1)), 0)),
        }
    }

    /// The positive case: a body local that survives an `await` is boxed, no
    /// closure can see it, so the terminal states must release it. Two stores —
    /// one on the resolve arm, one on the reject arm.
    #[test]
    fn a_confined_body_local_is_released_at_the_terminal_states() {
        let mut m = async_module(vec![
            awaited_let(50),
            awaited_let(51),
            Stmt::Return(Some(local_get(50)), 0),
        ]);
        run_async_pipeline(&mut m);
        assert_eq!(
            count_release_stores(&m.functions[0].body, 50),
            2,
            "expected a release on each terminal arm:\n{:#?}",
            m.functions[0].body
        );
    }

    fn preallocated(body: &[Stmt]) -> Vec<LocalId> {
        body.iter()
            .find_map(|s| match s {
                Stmt::PreallocateBoxes(ids) => Some(ids.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// A plain async local declared and read inside one resume state never
    /// survives a suspend: it keeps no heap-frame cell. One that crosses an
    /// await still does.
    #[test]
    fn a_state_local_binding_gets_no_frame_cell_but_a_crossing_one_does() {
        let mut m = async_module(vec![awaited_let(50), Stmt::Return(Some(local_get(50)), 0)]);
        run_async_pipeline(&mut m);
        assert!(
            !preallocated(&m.functions[0].body).contains(&50),
            "a binding confined to one resume state must stay an ordinary local:\n{:#?}",
            m.functions[0].body
        );
        let mut m = async_module(vec![
            awaited_let(50),
            awaited_let(51),
            Stmt::Return(Some(local_get(50)), 0),
        ]);
        run_async_pipeline(&mut m);
        assert!(
            preallocated(&m.functions[0].body).contains(&50),
            "a binding read after another await keeps its frame cell:\n{:#?}",
            m.functions[0].body
        );
    }

    /// Closure-visible locals are also named at both terminal arms. Runtime
    /// closure ownership defers their actual clear/publication until the last
    /// capturing closure dies.
    #[test]
    fn a_body_local_an_escaping_closure_can_see_is_deferred_at_runtime() {
        let escaping = closure(vec![Stmt::Return(Some(local_get(50)), 0)], Vec::new());
        let mut m = async_module(vec![awaited_let(50), Stmt::Return(Some(escaping), 0)]);
        run_async_pipeline(&mut m);
        assert_eq!(
            count_release_stores(&m.functions[0].body, 50),
            2,
            "a closure-visible local must be handed to runtime lifetime tracking:\n{:#?}",
            m.functions[0].body
        );
    }

    /// The whole activation frame releases at the terminal states — the user
    /// locals, `__gen_sent`, AND the state-machine control cells
    /// (`__gen_state`/`__gen_done`/`__gen_executing`). The control cells are
    /// safe to release because a stray duplicate resume observes the PARKED
    /// values (`js_bool_box_release` parks `true` = the terminal
    /// short-circuit, `js_i32_box_release` parks `-1` = no dispatch case),
    /// which reproduces the pre-release terminal path exactly.
    #[test]
    fn the_whole_activation_frame_is_released() {
        let mut m = async_module(vec![
            awaited_let(50),
            awaited_let(51),
            Stmt::Return(Some(local_get(50)), 0),
        ]);
        run_async_pipeline(&mut m);
        let body = &m.functions[0].body;
        let prealloc: Vec<LocalId> = body
            .iter()
            .find_map(|s| match s {
                Stmt::PreallocateBoxes(ids) => Some(ids.clone()),
                _ => None,
            })
            .expect("the activation preallocates its boxes");
        let incompletely_released: Vec<(LocalId, usize)> = prealloc
            .iter()
            .copied()
            .map(|id| (id, count_release_stores(body, id)))
            .filter(|(_, count)| *count != 2)
            .collect();
        assert!(
            incompletely_released.is_empty(),
            "every preallocated cell must release on both terminal arms; \
             observed {incompletely_released:?} in {prealloc:?}:\n{body:#?}"
        );
        assert!(
            count_release_stores(body, 50) == 2,
            "the user local releases on both terminal arms"
        );
    }

    /// The FORWARD direction of `the_whole_activation_frame_is_released`, and
    /// the invariant codegen's boxing analysis now leans on explicitly.
    ///
    /// `perry-codegen`'s `collect_prealloc_box_ids_in_stmts` deliberately does
    /// NOT let a `ReleaseBoxes` vote on which locals get boxed (a reclamation
    /// hint must not change a local's representation), and
    /// `emit_release_boxes` silently skips any id that is not in
    /// `boxed_vars`. Both are only harmless because the transform never
    /// releases an id it did not also preallocate. If that ever stops being
    /// true the release goes SILENTLY INERT — the leak comes back with every
    /// test still green — so it is asserted here rather than assumed.
    #[test]
    fn every_released_id_is_also_preallocated() {
        let mut m = async_module(vec![
            awaited_let(50),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 51,
                name: "w".into(),
                ty: perry_hir::types::Type::Any,
                mutable: true,
                init: Some(Expr::Await(Box::new(Expr::LocalGet(50)), 0)),
            },
            Stmt::Return(Some(local_get(51)), 0),
        ]);
        run_async_pipeline(&mut m);
        let body = &m.functions[0].body;

        let prealloc: std::collections::HashSet<LocalId> = body
            .iter()
            .filter_map(|s| match s {
                Stmt::PreallocateBoxes(ids) | Stmt::PreallocateTdzBoxes(ids) => Some(ids.clone()),
                _ => None,
            })
            .flatten()
            .collect();
        assert!(
            !prealloc.is_empty(),
            "the fixture must actually box something, or this test is vacuous"
        );

        let mut released: Vec<LocalId> = Vec::new();
        collect_released_ids(body, &mut released);
        assert!(
            !released.is_empty(),
            "the fixture must actually release something, or this test is vacuous"
        );

        let orphans: Vec<LocalId> = released
            .iter()
            .copied()
            .filter(|id| !prealloc.contains(id))
            .collect();
        assert!(
            orphans.is_empty(),
            "released ids {orphans:?} are never preallocated, so codegen will \
             skip them and the release becomes a silent no-op; \
             preallocated={prealloc:?}"
        );
    }

    /// Every id named by a `ReleaseBoxes` anywhere in `stmts`, including
    /// inside closures (releases live in the step closure's terminal arms).
    fn collect_released_ids(stmts: &[Stmt], out: &mut Vec<LocalId>) {
        for s in stmts {
            if let Stmt::ReleaseBoxes(ids) = s {
                out.extend(ids.iter().copied());
            }
            let mut exprs: Vec<&Expr> = Vec::new();
            match s {
                Stmt::Let { init: Some(e), .. }
                | Stmt::Expr(e)
                | Stmt::Throw(e)
                | Stmt::Return(Some(e), _) => exprs.push(e),
                Stmt::If { condition, .. } => exprs.push(condition),
                Stmt::While { condition, .. } | Stmt::DoWhile { condition, .. } => {
                    exprs.push(condition)
                }
                Stmt::Switch { discriminant, .. } => exprs.push(discriminant),
                _ => {}
            }
            for e in exprs {
                collect_released_in_expr(e, out);
            }
            match s {
                Stmt::If {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    collect_released_ids(then_branch, out);
                    if let Some(eb) = else_branch {
                        collect_released_ids(eb, out);
                    }
                }
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                    collect_released_ids(body, out)
                }
                Stmt::Try {
                    body,
                    catch,
                    finally,
                    ..
                } => {
                    collect_released_ids(body, out);
                    if let Some(c) = catch {
                        collect_released_ids(&c.body, out);
                    }
                    if let Some(f) = finally {
                        collect_released_ids(f, out);
                    }
                }
                Stmt::Switch { cases, .. } => {
                    for c in cases {
                        collect_released_ids(&c.body, out);
                    }
                }
                Stmt::Labeled { body, .. } => {
                    collect_released_ids(std::slice::from_ref(body.as_ref()), out)
                }
                _ => {}
            }
        }
    }

    fn collect_released_in_expr(e: &Expr, out: &mut Vec<LocalId>) {
        if let Expr::Closure { body, .. } = e {
            collect_released_ids(body, out);
        }
        perry_hir::walker::walk_expr_children(e, &mut |c| collect_released_in_expr(c, out));
    }

    #[test]
    fn release_stmts_are_one_release_boxes_stmt() {
        let stmts = build_box_release_stmts(&[3, 5]);
        assert_eq!(stmts.len(), 1);
        match &stmts[0] {
            Stmt::ReleaseBoxes(ids) => assert_eq!(ids.as_slice(), &[3, 5]),
            other => panic!("unexpected release stmt: {other:?}"),
        }
        assert!(
            build_box_release_stmts(&[]).is_empty(),
            "an empty release set emits nothing"
        );
    }
}
