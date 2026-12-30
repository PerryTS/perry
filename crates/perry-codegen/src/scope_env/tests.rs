//! Grouping-rule, map and codegen tests for scope context objects.

use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module, Stmt};

use super::{ScopeMap, group_scope_boxes};

fn let_num(id: u32, v: f64) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: format!("v{id}"),
        ty: Type::Number,
        mutable: true,
        init: Some(Expr::Number(v)),
    }
}

/// `() => { v1 = v1 + 1; …; return v_last }` over `ids`: captures and mutates.
fn mutating_closure(func_id: u32, ids: &[u32]) -> Expr {
    let mut body: Vec<Stmt> = ids
        .iter()
        .map(|&id| {
            Stmt::Expr(Expr::LocalSet(
                id,
                Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: perry_hir::BinaryOp::Add,
                    left: Box::new(Expr::LocalGet(id)),
                    right: Box::new(Expr::Number(1.0)),
                }),
            ))
        })
        .collect();
    body.push(Stmt::Return(ids.last().map(|id| Expr::LocalGet(*id)), 0));
    Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id,
        params: Vec::new(),
        return_type: Type::Any,
        body,
        captures: ids.to_vec(),
        mutable_captures: ids.to_vec(),
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: true,
        is_async: false,
        is_generator: false,
        is_strict: false,
    }
}

fn function(id: u32, body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id,
        name: format!("probe{id}"),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

fn module_with(body: Vec<Stmt>) -> Module {
    let mut module = Module::new("scope_env_probe.ts");
    module.functions.push(function(1, body));
    module
}

fn preallocs(stmts: &[Stmt]) -> Vec<Vec<u32>> {
    let mut out = Vec::new();
    super::analysis::for_each_stmt_shallow(stmts, &mut |s| {
        if let Stmt::PreallocateBoxes(ids) | Stmt::PreallocateTdzBoxes(ids) = s {
            out.push(ids.clone());
        }
    });
    out
}

/// `n` captured-and-mutated locals, all captured by ONE closure, which is
/// then called.
fn wide_body(n: u32) -> Vec<Stmt> {
    let ids: Vec<u32> = (10..10 + n).collect();
    let mut body: Vec<Stmt> = ids.iter().map(|&id| let_num(id, id as f64)).collect();
    body.push(Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: 9,
        name: "f".to_string(),
        ty: Type::Any,
        mutable: false,
        init: Some(mutating_closure(100, &ids)),
    });
    body.push(Stmt::Return(Some(Expr::LocalGet(9)), 0));
    body
}

#[test]
fn bindings_captured_by_the_same_closures_share_one_group() {
    let mut module = module_with(wide_body(6));
    group_scope_boxes(&mut module);
    let groups = preallocs(&module.functions[0].body);
    assert_eq!(groups, vec![(10..16).collect::<Vec<u32>>()]);
    // Inserted before the earliest home, so it dominates every member.
    assert!(matches!(
        module.functions[0].body[0],
        Stmt::PreallocateBoxes(_)
    ));
}

#[test]
fn different_capturing_closure_sets_share_the_scope_activation() {
    // x: f and g; y: g only; z: f only.
    let body = vec![
        let_num(1, 0.0),
        let_num(2, 0.0),
        let_num(3, 0.0),
        Stmt::Expr(mutating_closure(100, &[1, 3])),
        Stmt::Expr(mutating_closure(101, &[1, 2])),
    ];
    let mut module = module_with(body);
    group_scope_boxes(&mut module);
    let mut groups = preallocs(&module.functions[0].body);
    groups.sort();
    assert_eq!(groups, vec![vec![1, 2, 3]]);
}

#[test]
fn a_loop_body_group_is_allocated_inside_the_body() {
    let loop_body = vec![
        let_num(5, 1.0),
        let_num(6, 2.0),
        Stmt::Expr(mutating_closure(100, &[5, 6])),
    ];
    let body = vec![Stmt::While {
        condition: Expr::Bool(true),
        body: loop_body,
    }];
    let mut module = module_with(body);
    group_scope_boxes(&mut module);
    let Stmt::While { body, .. } = &module.functions[0].body[0] else {
        panic!("loop kept");
    };
    assert!(
        matches!(&body[0], Stmt::PreallocateBoxes(ids) if ids == &vec![5, 6]),
        "a per-iteration binding's scope object must be allocated per iteration: {body:?}"
    );
}

#[test]
fn a_reference_before_the_home_keeps_its_own_cell() {
    // `v7` is read by a closure created BEFORE its declaration: the home does
    // not dominate that reference, so it is not grouped.
    let body = vec![
        let_num(8, 0.0),
        Stmt::Expr(mutating_closure(100, &[7, 8])),
        let_num(7, 0.0),
    ];
    let mut module = module_with(body);
    group_scope_boxes(&mut module);
    let groups = preallocs(&module.functions[0].body);
    assert_eq!(groups, vec![vec![8]]);
}

#[test]
fn the_map_follows_the_group_statements() {
    let mut module = module_with(wide_body(3));
    group_scope_boxes(&mut module);
    let boxed = crate::codegen::boxed_locals::collect_module_boxed_vars(&module);
    let map = ScopeMap::build(&module, &boxed, &Default::default());
    let slots: Vec<_> = (10..13).map(|id| map.slot(id).expect("grouped")).collect();
    assert!(slots.iter().all(|s| s.rep == 10 && s.len == 3 && !s.tdz));
    assert_eq!(
        slots.iter().map(|s| s.index).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    assert_eq!(map.collapse_captures(vec![12, 5, 10, 11]), vec![10, 5]);
    // A module global never joins, even if a group statement names it.
    let globals = std::collections::HashMap::from([(11u32, "g".to_string())]);
    let map = ScopeMap::build(&module, &boxed, &globals);
    assert!(map.slot(11).is_none());
    assert_eq!(map.members(10), &[10, 12]);
}

/// A closure's capture map answers for every binding of a captured group,
/// named by its body or not, and for nothing else of the scope.
#[test]
fn a_capture_map_answers_for_every_member_of_a_captured_group() {
    let mut module = module_with(wide_body(3));
    group_scope_boxes(&mut module);
    let boxed = crate::codegen::boxed_locals::collect_module_boxed_vars(&module);
    let map = ScopeMap::build(&module, &boxed, &Default::default());
    let layout = map.collapse_captures(vec![5, 12, 7]);
    assert_eq!(layout, vec![5, 10, 7]);
    let captures = super::captures::CaptureMap::new(&layout, &map);
    for (id, index) in [(5, 0), (10, 1), (11, 1), (12, 1), (7, 2)] {
        assert_eq!(captures.get(&id), Some(&index), "binding {id}");
    }
    assert!(!captures.contains_key(&9) && !captures.contains_key(&13));
    let ids: std::collections::BTreeSet<u32> = captures.binding_ids().collect();
    assert_eq!(ids, [5, 7, 10, 11, 12].into());
    // The group is not captured: none of its members is.
    let captures = super::captures::CaptureMap::new(&[5], &map);
    assert!(captures.get(&10).is_none() && captures.get(&11).is_none());
    assert!(super::captures::CaptureMap::default().is_empty());
}

/// R-INT-CELL: the int word cannot hold the `undefined` a parameter's default
/// is tested against, so a defaulted parameter keeps its NaN-boxed slot.
#[test]
fn a_defaulted_parameter_is_no_int_cell() {
    let param = |id, default| perry_hir::Param {
        byte_offset: 0,
        id,
        name: format!("p{id}"),
        ty: Type::Number,
        default,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    };
    let mut module = module_with(vec![
        let_num(10, 0.0),
        Stmt::Return(Some(mutating_closure(100, &[10, 1, 2])), 0),
    ]);
    module.functions[0].params = vec![param(1, None), param(2, Some(Expr::Integer(5)))];
    group_scope_boxes(&mut module);
    let boxed = crate::codegen::boxed_locals::collect_module_boxed_vars(&module);
    let map = ScopeMap::build(&module, &boxed, &Default::default());
    let mut facts = crate::codegen::ElisionFacts::default();
    facts.int32_inputs.extend([1, 2, 10]);
    let none = Default::default();
    let admitted = |defaulted: &std::collections::HashSet<u32>| {
        let cells =
            super::int_cell::admit(&module, &map, &facts, &none, &none, defaulted, &|_| false);
        let mut ids: Vec<u32> = cells.into_keys().collect();
        ids.sort_unstable();
        ids
    };
    assert_eq!(admitted(&none), vec![1, 2, 10], "all three are candidates");
    assert_eq!(admitted(&super::defaulted_params(&module)), vec![1, 10]);
}

/// `switch (2) { case 1: <case1>; case 2: return typeof v7 }` — the
/// #4926 / #11771 shape: case 2 is in `v7`'s scope, but entering at case 2
/// skips case 1's `let`, so the home never ran there.
fn switch_read_from_next_case(case1: Vec<Stmt>) -> Vec<Stmt> {
    vec![Stmt::Switch {
        byte_offset: 0,
        discriminant: Expr::Number(2.0),
        cases: vec![
            perry_hir::SwitchCase {
                test: Some(Expr::Number(1.0)),
                body: case1,
            },
            perry_hir::SwitchCase {
                test: Some(Expr::Number(2.0)),
                body: vec![Stmt::Return(
                    Some(Expr::TypeOf(Box::new(Expr::LocalGet(7)))),
                    0,
                )],
            },
        ],
    }]
}

#[test]
fn the_first_statement_of_the_next_case_is_outside_the_home_list() {
    // The statement right after the home list is numbered exactly `end`; an
    // inclusive bound let it through and case 2 read a scope object that was
    // never allocated (#11771).
    let mut module = module_with(switch_read_from_next_case(vec![
        let_num(7, 5.0),
        Stmt::Expr(mutating_closure(100, &[7])),
    ]));
    group_scope_boxes(&mut module);
    assert!(preallocs(&module.functions[0].body).is_empty());
    let boxed = crate::codegen::boxed_locals::collect_module_boxed_vars(&module);
    assert!(ScopeMap::build(&module, &boxed, &Default::default()).is_empty());
}

#[test]
fn a_lowered_case_preallocation_read_from_the_next_case_keeps_its_cell() {
    // The HIR lowering's own shape: the case body opens with the binding's
    // preallocation. The map must still refuse it, so the binding keeps its
    // entry-initialized per-binding cell and the skipped read is `undefined`.
    let mut module = module_with(switch_read_from_next_case(vec![
        Stmt::PreallocateBoxes(vec![7]),
        let_num(7, 5.0),
        Stmt::Expr(mutating_closure(100, &[7])),
    ]));
    group_scope_boxes(&mut module);
    let boxed = crate::codegen::boxed_locals::collect_module_boxed_vars(&module);
    assert!(boxed.contains(&7));
    let map = ScopeMap::build(&module, &boxed, &Default::default());
    assert!(map.slot(7).is_none(), "{map:?}");
}

#[test]
fn a_reference_in_the_last_statement_of_the_home_list_still_groups() {
    // Control for the bound: the home list's own last statement is inside it.
    let mut module = module_with(switch_read_from_next_case(vec![
        Stmt::PreallocateBoxes(vec![7]),
        let_num(7, 5.0),
        Stmt::Expr(mutating_closure(100, &[7])),
        Stmt::Return(Some(Expr::LocalGet(7)), 0),
    ]));
    // Drop case 2's read: only the in-list references remain.
    if let Stmt::Switch { cases, .. } = &mut module.functions[0].body[0] {
        cases[1].body = vec![Stmt::Return(None, 0)];
    }
    group_scope_boxes(&mut module);
    let boxed = crate::codegen::boxed_locals::collect_module_boxed_vars(&module);
    let map = ScopeMap::build(&module, &boxed, &Default::default());
    assert!(map.slot(7).is_some(), "{map:?}");
}

fn compile_ir(module: &Module) -> String {
    let options = crate::CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        program_has_worker: false,
        program_has_thread_agents: false,
        ..crate::CompileOptions::default()
    };
    String::from_utf8(crate::compile_module(module, options).expect("module compiles"))
        .expect("LLVM IR is UTF-8")
}

/// Root slots under either lowering: native `alloca i64` or a
/// shadow-slot bind.
fn root_slots(fn_ir: &str) -> usize {
    fn_ir.matches("alloca i64").count() + fn_ir.matches("@js_shadow_slot_bind(").count()
}

/// The owner's cost model: a frame with N captured-and-mutated bindings pays
/// ONE root for them, not N. Measured as the root-count DIFFERENCE between a
/// 12-binding and a 2-binding frame, which cancels every root unrelated to
/// the bindings. The control arm (no grouping pass: one cell per binding, the
/// #11179 shape) must show the difference, or the test could not fail.
#[test]
fn a_scope_group_costs_one_root_not_one_per_binding() {
    let roots = |n: u32, grouped: bool| {
        let mut module = module_with(wide_body(n));
        if grouped {
            group_scope_boxes(&mut module);
        }
        let ir = compile_ir(&module);
        let fn_ir =
            crate::testing::root_slots::function_slice(&ir, "perry_fn_scope_env_probe_ts__probe1");
        assert!(
            fn_ir.contains(if grouped {
                "@js_scope_alloc("
            } else {
                "@js_box_alloc_bits("
            }),
            "the subject must be live in the artifact:\n{fn_ir}"
        );
        (root_slots(fn_ir), fn_ir.matches("@js_scope_alloc(").count())
    };
    let (grouped_wide, allocs_wide) = roots(12, true);
    let (grouped_narrow, allocs_narrow) = roots(2, true);
    assert_eq!(allocs_wide, 1, "one scope object for the whole group");
    assert_eq!(allocs_narrow, 1);
    assert_eq!(
        grouped_wide, grouped_narrow,
        "ten more grouped bindings must not add a single root"
    );
    let (cells_wide, _) = roots(12, false);
    let (cells_narrow, _) = roots(2, false);
    assert!(
        cells_wide >= cells_narrow + 10,
        "control: per-binding cells pay a root each ({cells_narrow} -> {cells_wide})"
    );
}

#[test]
fn a_reassigned_scoped_array_keeps_only_a_guarded_read_claim() {
    let mut read = mutating_closure(100, &[1]);
    if let Expr::Closure { body, .. } = &mut read {
        *body = vec![
            Stmt::Expr(Expr::IndexGet {
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
                object: Box::new(Expr::LocalGet(1)),
                index: Box::new(Expr::Integer(0)),
            }),
            Stmt::Expr(Expr::LocalSet(1, Box::new(Expr::Array(vec![], None)))),
        ];
    }
    let mut module = module_with(vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "items".into(),
            ty: Type::Array(Box::new(Type::Any)),
            mutable: true,
            init: Some(Expr::Array(vec![], None)),
        },
        Stmt::Expr(read),
    ]);
    group_scope_boxes(&mut module);
    let ir = compile_ir(&module);
    assert!(
        ir.contains("arr.guard.deref"),
        "scoped read must be guarded: {ir}"
    );
}

/// The closure side of the same model: the capturing closure holds ONE
/// capture slot for the group.
#[test]
fn a_closure_captures_a_group_through_one_slot() {
    let mut module = module_with(wide_body(8));
    group_scope_boxes(&mut module);
    let ir = compile_ir(&module);
    let fn_ir =
        crate::testing::root_slots::function_slice(&ir, "perry_fn_scope_env_probe_ts__probe1");
    let births: Vec<_> = fn_ir
        .lines()
        .filter(|line| line.contains("@js_closure_alloc_small"))
        .collect();
    assert_eq!(
        births.len(),
        1,
        "one bulk capture birth for the group:\n{fn_ir}"
    );
    assert!(
        fn_ir
            .lines()
            .any(|line| line.contains("or i64") && line.trim_end().ends_with(", 1")),
        "the closure's capture count must be 1:\n{fn_ir}"
    );
    assert!(
        !fn_ir.contains("@js_closure_set_box_capture_ptr")
            && !fn_ir.contains("@js_closure_set_capture_bits"),
        "the single grouped capture is installed at birth:\n{fn_ir}"
    );
}

/// Escape/mutation analysis: a binding written only BEFORE any closure that
/// captures it is created is captured by value and gets no cell at all; one
/// written after a capture is still boxed.
#[test]
fn writes_before_every_capture_need_no_cell() {
    let early_writes = vec![
        let_num(1, 0.0),
        Stmt::Expr(Expr::LocalSet(1, Box::new(Expr::Number(5.0)))),
        Stmt::Expr(Expr::Closure {
            type_params: Vec::new(),
            byte_offset: 0,
            func_id: 100,
            params: Vec::new(),
            return_type: Type::Any,
            body: vec![Stmt::Return(Some(Expr::LocalGet(1)), 0)],
            captures: vec![1],
            mutable_captures: Vec::new(),
            captures_this: false,
            captures_new_target: false,
            construct_only: false,
            enclosing_class: None,
            is_arrow: true,
            is_async: false,
            is_generator: false,
            is_strict: false,
        }),
    ];
    assert!(!crate::boxed_vars::collect_boxed_vars(&early_writes).contains(&1));
    let mut late_write = early_writes.clone();
    late_write.push(Stmt::Expr(Expr::LocalSet(1, Box::new(Expr::Number(6.0)))));
    assert!(crate::boxed_vars::collect_boxed_vars(&late_write).contains(&1));
}

pub(super) fn pointer_scope_store_ir() -> String {
    let mut body = wide_body(2);
    // Keep both bindings pointer-capable, and make the closure perform a
    // pointer store instead of the numeric updates used by the grouping test.
    for stmt in &mut body {
        if let Stmt::Let { id, ty, init, .. } = stmt {
            if *id == 10 || *id == 11 {
                *ty = Type::Any;
                *init = Some(Expr::String("before".into()));
            }
            if *id == 9
                && let Some(Expr::Closure { body, .. }) = init
            {
                *body = vec![
                    Stmt::Expr(Expr::LocalSet(10, Box::new(Expr::LocalGet(11)))),
                    Stmt::Return(Some(Expr::LocalGet(10)), 0),
                ];
            }
        }
    }
    let mut module = module_with(body);
    group_scope_boxes(&mut module);
    let ir = compile_ir(&module);
    assert!(
        ir.contains("call i64 @js_scope_alloc("),
        "probe must use a scope"
    );
    ir
}

#[test]
fn pointer_scope_stores_use_the_shared_inline_barrier_filter() {
    let ir = pointer_scope_store_ir();
    // The shared census checks these def chains and runs all four mutation
    // controls for scope_set as well as the field/element stems.
    assert!(ir.contains("scope_set.barrier.maybe."));
    assert!(ir.contains("call void @js_write_barrier_slot_validated_parent("));
    assert!(!ir.contains("call void @js_write_barrier("));
}

#[test]
fn an_inner_activation_is_not_retained_by_an_outer_capture() {
    let mut module = module_with(vec![
        let_num(1, 0.0),
        Stmt::Expr(mutating_closure(100, &[1])),
        Stmt::If {
            condition: Expr::Bool(true),
            then_branch: vec![let_num(2, 7.0), Stmt::Expr(mutating_closure(101, &[1, 2]))],
            else_branch: None,
        },
    ]);
    group_scope_boxes(&mut module);
    let boxed = crate::codegen::boxed_locals::collect_module_boxed_vars(&module);
    let map = ScopeMap::build(&module, &boxed, &Default::default());
    let outer = map.slot(1).expect("outer scoped");
    let inner = map.slot(2).expect("inner scoped");
    assert_ne!(outer.rep, inner.rep);
    assert_eq!(map.members(outer.rep), &[1]);
    assert_eq!(map.members(inner.rep), &[2]);
    assert_eq!(map.collapse_captures(vec![1]), vec![outer.rep]);
    assert_eq!(
        map.collapse_captures(vec![1, 2]),
        vec![outer.rep, inner.rep]
    );
    // Negative control: the old flattened shape really does merge them.
    let mut flat = module_with(vec![
        let_num(1, 0.0),
        Stmt::Expr(mutating_closure(100, &[1])),
        let_num(2, 7.0),
        Stmt::Expr(mutating_closure(101, &[1, 2])),
    ]);
    group_scope_boxes(&mut flat);
    let boxed = crate::codegen::boxed_locals::collect_module_boxed_vars(&flat);
    let map = ScopeMap::build(&flat, &boxed, &Default::default());
    assert_eq!(map.slot(1).unwrap().rep, map.slot(2).unwrap().rep);
    assert_eq!(map.members(map.slot(1).unwrap().rep), &[1, 2]);
}

/// A group's one frame root is the representative's shadow slot, so its
/// lexical-death clear must wait for the last reference to ANY member, not
/// just the representative. `late` is the member the statement after the
/// closure writes (`42`): with the representative (10) the clear is after
/// that write in both arms; with the other member (11) it must be too. A clear
/// that only counted the representative's references lands before the write,
/// and a moving collection in between leaves the frame holding the scope
/// object's retired copy (ajv's `properties` generator).
///
/// Returns (clears before the write, clears after it) in the probe function.
fn group_root_clears_around_write(late: u32) -> (usize, usize) {
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let mut module = module_with(vec![
        let_num(10, 1.0),
        let_num(11, 2.0),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 9,
            name: "f".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(mutating_closure(100, &[10, 11])),
        },
        Stmt::Expr(Expr::LocalSet(late, Box::new(Expr::Number(42.0)))),
        Stmt::Expr(Expr::LocalGet(9)),
        Stmt::Return(Some(Expr::LocalGet(9)), 0),
    ]);
    group_scope_boxes(&mut module);
    let boxed = crate::codegen::boxed_locals::collect_module_boxed_vars(&module);
    let map = ScopeMap::build(&module, &boxed, &Default::default());
    assert_eq!(map.slot(10).expect("scoped").rep, 10, "{map:?}");
    assert_eq!(map.slot(11).expect("scoped").rep, 10, "{map:?}");

    let ir = compile_ir(&module);
    let fn_ir =
        crate::testing::root_slots::function_slice(&ir, "perry_fn_scope_env_probe_ts__probe1");
    let lines: Vec<&str> = fn_ir.lines().collect();
    let write_at = lines
        .iter()
        .position(|l| l.contains("bitcast double 42.0 to i64"))
        .unwrap_or_else(|| panic!("the write of 42 is not in the artifact:\n{fn_ir}"));
    let is_clear = |l: &str| l.contains("@js_shadow_slot_set(") && l.trim_end().ends_with("i64 0)");
    let before = lines[..write_at].iter().filter(|l| is_clear(l)).count();
    let after = lines[write_at..].iter().filter(|l| is_clear(l)).count();
    (before, after)
}

#[test]
fn a_group_root_outlives_the_last_reference_to_any_member() {
    let (rep_before, rep_after) = group_root_clears_around_write(10);
    let (member_before, member_after) = group_root_clears_around_write(11);
    assert!(
        rep_after >= 1,
        "control: the root is cleared after the representative's last reference \
         ({rep_before} before, {rep_after} after the write)"
    );
    assert_eq!(
        (member_before, member_after),
        (rep_before, rep_after),
        "a write through a later member must keep the root live exactly as one through the \
         representative does"
    );
}

/// R-INT-CELL: two frames create one closure whose emitted body names the
/// first frame's binding. The slot is read and written under both ids, so
/// both are int cells or neither is.
#[test]
fn a_binding_shared_through_one_closure_body_is_an_int_cell_under_every_id() {
    let frame = |id: u32| {
        vec![
            let_num(id, 0.0),
            let_num(id + 1, 0.0),
            Stmt::Return(Some(mutating_closure(100, &[id, id + 1])), 0),
        ]
    };
    let mut module = module_with(frame(10));
    module.functions.push(function(2, frame(20)));
    group_scope_boxes(&mut module);
    assert_eq!(
        perry_hir::shared_capture_bindings(&module),
        vec![(20, 10), (21, 11)]
    );
    let boxed = crate::codegen::boxed_locals::collect_module_boxed_vars(&module);
    let map = ScopeMap::build(&module, &boxed, &Default::default());
    let none = Default::default();
    let admitted = |ids: &[u32]| {
        let mut facts = crate::codegen::ElisionFacts::default();
        facts.int32_inputs.extend(ids.iter().copied());
        let cells = super::int_cell::admit(&module, &map, &facts, &none, &none, &none, &|_| false);
        let mut ids: Vec<u32> = cells.into_keys().collect();
        ids.sort_unstable();
        ids
    };
    assert_eq!(admitted(&[10, 11, 20, 21]), vec![10, 11, 20, 21]);
    assert_eq!(
        admitted(&[11, 20, 21]),
        vec![11, 21],
        "the body's id is none"
    );
    assert_eq!(
        admitted(&[10, 11, 20]),
        vec![10, 20],
        "a frame's id is none"
    );
}

/// `root_slots` reads the scan spelling of a home and nothing else.
#[test]
fn root_slots_counts_homes_and_shadow_binds_only_scope_env() {
    let ir = "  %a = alloca double\n  %b = alloca i64\n  %c = alloca i32\n  %d = alloca ptr\n  call void @js_shadow_slot_bind(i32 0, ptr %b)\n";
    assert_eq!(root_slots(ir), 2);
    assert_eq!(
        root_slots("  %a = alloca double\n  %c = alloca [6 x i64]\n"),
        0
    );
}
