use perry_hir::{BinaryOp, CompareOp, Expr, Function, Module, Param, Stmt, UpdateOp, types::Type};

fn get(id: u32) -> Expr {
    Expr::LocalGet(id)
}
fn index(a: u32, i: Expr) -> Expr {
    Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(get(a)),
        index: Box::new(i),
    }
}
fn bin(op: BinaryOp, l: Expr, r: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op,
        left: Box::new(l),
        right: Box::new(r),
    }
}
fn let_(id: u32, init: Expr, mutable: bool) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: format!("v{id}"),
        ty: Type::Any,
        mutable,
        init: Some(init),
    }
}
/// `s` as a `let` / `const` of the source; [`let_`] makes a `var`.
fn lexical(mut s: Stmt) -> Stmt {
    if let Stmt::Let { lexical, .. } = &mut s {
        *lexical = true;
    }
    s
}
fn ir(kind: &str, body: Vec<Stmt>) -> String {
    ir_with_facts(kind, body, Default::default())
}
fn ir_with_facts(kind: &str, body: Vec<Stmt>, facts: crate::codegen::ElisionFacts) -> String {
    ir_with_param_type(Type::Named(kind.into()), body, facts)
}
fn ir_with_param_type(
    receiver: Type,
    body: Vec<Stmt>,
    facts: crate::codegen::ElisionFacts,
) -> String {
    ir_loop(
        receiver,
        Expr::Integer(0),
        CompareOp::Lt,
        Expr::Integer(4),
        body,
        facts,
    )
}
/// `operate(a, scale, b, lo, hi) { for (let v3 = start; v3 <op> bound; v3++) body; return a[0] }`.
fn ir_loop(
    receiver: Type,
    start: Expr,
    op: CompareOp,
    bound: Expr,
    body: Vec<Stmt>,
    facts: crate::codegen::ElisionFacts,
) -> String {
    ir_loop_init(receiver, start, op, bound, body, facts, false)
}
/// As [`ir_loop`]; `assign`: `var v3; for (v3 = start; ...)` (R-REGION-ASSIGN).
fn ir_loop_init(
    receiver: Type,
    start: Expr,
    op: CompareOp,
    bound: Expr,
    body: Vec<Stmt>,
    facts: crate::codegen::ElisionFacts,
    assign: bool,
) -> String {
    let kind = receiver;
    let mut prelude = Vec::new();
    let init = if assign {
        prelude.push(Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 3,
            name: "v3".into(),
            ty: Type::Any,
            mutable: true,
            init: None,
        });
        Stmt::Expr(Expr::LocalSet(3, Box::new(start)))
    } else {
        let_(3, start, true)
    };
    let mut m = Module::new("indexed_owner_contract");
    let param = |id, name: &str, ty| Param {
        byte_offset: 0,
        id,
        name: name.into(),
        ty,
        default: None,
        decorators: vec![],
        is_rest: false,
        optional: false,
        arguments_object: None,
    };
    m.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "operate".into(),
        type_params: vec![],
        params: vec![
            param(1, "a", kind.clone()),
            param(2, "scale", Type::Any),
            param(7, "b", kind.clone()),
            param(8, "lo", Type::Any),
            param(9, "hi", Type::Any),
        ],
        return_type: Type::Any,
        body: prelude
            .into_iter()
            .chain([Stmt::For {
                init: Some(Box::new(init)),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op,
                    left: Box::new(get(3)),
                    right: Box::new(bound),
                }),
                update: Some(Expr::Update {
                    id: 3,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                body,
            }])
            .chain([Stmt::Return(Some(index(1, Expr::Integer(0))), 0)])
            .collect(),
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    for (id, f) in &facts.numeric_functions {
        let mut def = m.functions[0].clone();
        def.id = *id;
        def.name = format!("numeric_leaf_{id}");
        def.params = f
            .params
            .iter()
            .map(|id| param(*id, &format!("p{id}"), Type::Number))
            .collect();
        def.body = vec![Stmt::Return(Some(f.expression.to_hir()), 0)];
        m.functions.push(def);
    }
    String::from_utf8(
        crate::compile_module(
            &m,
            crate::CompileOptions {
                emit_ir_only: true,
                program_facts: crate::codegen::ProgramFactsView {
                    elision: std::sync::Arc::new(facts),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap(),
    )
    .unwrap()
}
#[test]
fn the_check_build_tick_keeps_a_region_call_free_and_a_witness_call_does_not() {
    let raw = |s: &str| crate::inst::LlInst::Raw(s.to_owned());
    assert!(
        !raw("  call void @perry_verify_facts_tick() \"gc-leaf-function\"").is_gc_unsafe_call()
    );
    assert!(
        raw("  %r1 = call i32 @perry_verify_facts_miss(double 0.0, i64 1, i64 2)")
            .is_gc_unsafe_call()
    );
    // The tick does not hide another call written on the same raw line.
    assert!(
        raw("  call void @perry_verify_facts_tick() ; call void @js_gc_collect()")
            .is_gc_unsafe_call()
    );
    assert!(
        raw("  call void @js_gc_collect() ; call void @perry_verify_facts_tick()")
            .is_gc_unsafe_call()
    );
    let mut f = crate::function::LlFunction::new("f", crate::types::VOID, vec![]);
    f.create_block("region")
        .call_void("perry_verify_facts_tick", &[]);
    assert!(!f.blocks().last().unwrap().contains_gc_unsafe_call());
    f.create_block("call").call_void("js_gc_poll", &[]);
    assert!(f.blocks().last().unwrap().contains_gc_unsafe_call());
}

fn rmw() -> Vec<Stmt> {
    vec![
        let_(4, get(1), false),
        let_(5, get(3), false),
        Stmt::Expr(Expr::IndexSet {
            object: Box::new(get(4)),
            index: Box::new(get(5)),
            value: Box::new(bin(BinaryOp::Add, index(4, get(5)), get(2))),
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        }),
    ]
}
#[test]
fn owner_and_index_guards_admit_a_call_free_rmw_region_for_numeric_widths() {
    for kind in [
        "Int8Array",
        "Uint8Array",
        "Int16Array",
        "Uint16Array",
        "Int32Array",
        "Uint32Array",
        "Float32Array",
        "Float64Array",
    ] {
        let ir = ir(kind, rmw());
        let mut entered = false;
        for function in ir.split("\ndefine") {
            let Some(start) = function.find("\nindexed.owner.fast.") else {
                continue;
            };
            let fast_label = function[start + 1..]
                .lines()
                .next()
                .unwrap()
                .trim_end_matches(':');
            assert!(
                function[..start].contains(&format!("label %{fast_label}")),
                "{kind}: fast region must be entered"
            );
            let mut blocks = std::collections::BTreeMap::<String, String>::new();
            let mut current = String::new();
            for line in function.lines() {
                if !line.starts_with(' ') && line.ends_with(':') {
                    current = line.trim_end_matches(':').to_owned();
                } else {
                    blocks
                        .entry(current.clone())
                        .or_default()
                        .push_str(&format!("{line}\n"));
                }
            }
            let mut pending = vec![fast_label.to_owned()];
            let mut seen = std::collections::BTreeSet::new();
            let mut fast = String::new();
            while let Some(label) = pending.pop() {
                if label.starts_with("indexed.owner.exit.") || !seen.insert(label.clone()) {
                    continue;
                }
                let block = &blocks[&label];
                for edge in block.split("label %").skip(1) {
                    pending.push(
                        edge.chars()
                            .take_while(|c| c.is_alphanumeric() || *c == '.' || *c == '_')
                            .collect(),
                    );
                }
                fast.push_str(block);
            }
            assert!(
                fast.contains("load ") && fast.contains("store "),
                "{kind}: real indexed operations"
            );
            assert!(
                !fast.contains("@js_"),
                "{kind}: no semantic exits or safepoints in admitted region"
            );
            assert!(
                function.contains("for.indexed_owner_slow"),
                "complete original loop retained"
            );
            entered = true;
        }
        assert!(entered, "{kind}: admitted loop missing");
    }
}
#[test]
fn effectful_rhs_keeps_the_original_evaluation_order_lowering() {
    let mut body = rmw();
    if let Stmt::Expr(Expr::IndexSet { value, .. }) = &mut body[2] {
        **value = bin(
            BinaryOp::Add,
            index(4, get(5)),
            Expr::Call {
                byte_end: 0,
                callee: Box::new(get(2)),
                args: vec![],
                type_args: vec![],
                byte_offset: 0,
                callee_text: None,
            },
        );
    }
    let ir = ir("Float64Array", body);
    assert!(!ir.contains("indexed.owner.fast"));
}
#[test]
fn fractional_and_unbounded_indices_do_not_receive_an_interval_proof() {
    let body = vec![Stmt::Expr(Expr::IndexSet {
        object: Box::new(get(1)),
        index: Box::new(bin(BinaryOp::Div, get(3), Expr::Integer(2))),
        value: Box::new(Expr::Integer(7)),
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
    })];
    assert!(!ir("Float64Array", body).contains("indexed.owner.fast"));
}

#[test]
fn disjoint_owner_scopes_have_dynamic_single_scope_declarations_and_verify() {
    let mut body = rmw();
    if let Stmt::Expr(Expr::IndexSet { value, .. }) = &mut body[2] {
        **value = bin(BinaryOp::Add, index(4, get(5)), index(7, get(3)));
    }
    let ir = ir("Float64Array", body);
    assert!(ir.contains("call void @llvm.experimental.noalias.scope.decl(metadata"));
    assert!(ir.contains("!alias.scope !{") && ir.contains("!noalias !{"));
    let context = inkwell::context::Context::create();
    let buffer = inkwell::memory_buffer::MemoryBuffer::create_from_memory_range_copy(
        ir.as_bytes(),
        "indexed-owners",
    );
    let module = context
        .create_module_from_ir(buffer)
        .expect("owner-region LLVM parses");
    module.verify().expect("dynamic owner-region scopes verify");
    // Split modules build bodies through the native reader: the same
    // emission must construct there with every scope declaration and
    // attachment LLVM's parse keeps.
    let llvm = module.print_to_string().to_string();
    let reader = crate::dialect::tests::reader_module_print(&ir);
    for form in [
        "call void @llvm.experimental.noalias.scope.decl(metadata",
        "!alias.scope !",
        "!noalias !",
    ] {
        assert!(llvm.contains(form), "LLVM parse lost `{form}`");
        assert_eq!(
            llvm.matches(form).count(),
            reader.matches(form).count(),
            "reader and LLVM disagree on `{form}`"
        );
    }
}

#[test]
fn static_allocation_range_and_numeric_proofs_remove_all_admission_checks() {
    let mut facts = crate::codegen::ElisionFacts::default();
    facts.indexed_owners.insert(
        1,
        crate::codegen::FactsIndexedOwner {
            kind: 7,
            min_len: 4,
            exact_len: Some(4),
            fixed_len: None,
            entry_born: true,
            allocations: vec!["birth:a".into()],
            named: false,
        },
    );
    facts.number_inputs.insert(2);
    let text = ir_with_facts("Float64Array", rmw(), facts);
    assert!(text.contains("indexed.owner.fast"));
    assert!(
        !text.contains("indexed.owner.admitted"),
        "static proof must remove the guards themselves"
    );
    assert!(
        text.contains("indexed.owner.attached"),
        "a birth extent holds only while the buffer is attached: one live-length test"
    );
    assert!(
        ir("Float64Array", rmw()).contains("indexed.owner.admitted"),
        "unproven annotations still need guards"
    );
}
#[test]
fn nested_numeric_loops_keep_scalar_recurrences_in_native_slots() {
    let inner = Stmt::For {
        init: Some(Box::new(lexical(let_(8, Expr::Integer(0), true)))),
        condition: Some(Expr::Compare {
            byte_offset: 0,
            op: CompareOp::Lt,
            left: Box::new(get(8)),
            right: Box::new(Expr::Integer(4)),
        }),
        update: Some(Expr::Update {
            id: 8,
            op: UpdateOp::Increment,
            prefix: false,
        }),
        body: vec![Stmt::Expr(Expr::LocalSet(
            9,
            Box::new(bin(BinaryOp::Add, get(9), index(1, get(8)))),
        ))],
    };
    let text = ir(
        "Float64Array",
        vec![
            lexical(let_(9, Expr::Integer(0), true)),
            inner,
            Stmt::Expr(Expr::IndexSet {
                object: Box::new(get(7)),
                index: Box::new(get(3)),
                value: Box::new(get(9)),
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
            }),
        ],
    );
    assert!(text.contains("indexed.owner.nested."));
    let context = inkwell::context::Context::create();
    let buffer = inkwell::memory_buffer::MemoryBuffer::create_from_memory_range_copy(
        text.as_bytes(),
        "nested-owner",
    );
    context
        .create_module_from_ir(buffer)
        .unwrap()
        .verify()
        .unwrap();
}

/// `for (v3..) { let acc = 0; for (i < 4) acc += a[i]; lo(acc) }`: the call keeps
/// the outer loop out of the region, so `acc` enters the inner one as a double.
#[test]
fn a_bounded_byte_sum_is_reassociable_in_the_region() {
    let sum = |receiver: &str, read: Expr| {
        let inner = Stmt::For {
            init: Some(Box::new(lexical(let_(20, Expr::Integer(0), true)))),
            condition: Some(Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Lt,
                left: Box::new(get(20)),
                right: Box::new(Expr::Integer(4)),
            }),
            update: Some(Expr::Update {
                id: 20,
                op: UpdateOp::Increment,
                prefix: false,
            }),
            body: vec![Stmt::Expr(Expr::LocalSet(
                21,
                Box::new(bin(BinaryOp::Add, get(21), read)),
            ))],
        };
        let text = ir(
            receiver,
            vec![
                lexical(let_(21, Expr::Integer(0), true)),
                inner,
                Stmt::Expr(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(get(8)),
                    args: vec![get(21)],
                    type_args: vec![],
                    byte_offset: 0,
                    callee_text: None,
                }),
            ],
        );
        (fast_blocks(&text).concat(), text)
    };
    let byte = || Expr::Uint8ArrayGet {
        element_offset: 0,
        array: Box::new(get(1)),
        index: Box::new(get(20)),
    };
    let (bytes, text) = sum("Uint8Array", byte());
    assert!(bytes.contains("fadd reassoc double"), "{bytes}");
    // A parameter's declaration proves no bytes: the entry tests the sum.
    assert!(text.contains("call double @llvm.floor.f64"), "{text}");
    for (other, _) in [
        sum("Float64Array", index(1, get(20))),
        sum("Float64Array", byte()),
    ] {
        assert!(other.contains("fadd double"), "{other}");
        assert!(!other.contains("reassoc"), "{other}");
    }
}

#[test]
fn certified_numeric_leaf_calls_are_emitted_without_a_call_in_the_region() {
    let mut facts = crate::codegen::ElisionFacts::default();
    facts.numeric_functions.insert(
        90,
        crate::codegen::FactsNumericFunction {
            params: vec![10, 11],
            expression: crate::codegen::FactsNumericExpr::from_hir(&bin(
                BinaryOp::Div,
                Expr::Number(1.0),
                bin(BinaryOp::Add, get(10), get(11)),
            ))
            .unwrap(),
        },
    );
    let text = ir_with_facts(
        "Float64Array",
        vec![Stmt::Expr(Expr::IndexSet {
            object: Box::new(get(1)),
            index: Box::new(get(3)),
            value: Box::new(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::FuncRef(90)),
                args: vec![get(3), get(2)],
                type_args: vec![],
                byte_offset: 0,
                callee_text: None,
            }),
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })],
        facts,
    );
    let fast = text
        .split("\nindexed.owner.fast.")
        .nth(1)
        .expect("pure call admitted")
        .split("\nindexed.owner.exit.")
        .next()
        .unwrap();
    assert!(fast.contains("fdiv double"));
    assert!(!fast.contains("call "));
}

/// The loop counter through `| 0`, in a local or by a helper that returns it,
/// is the counter: one entry window, no second test. Anything else ToInt32
/// may change, or the body changes afterwards, keeps the original loop.
#[test]
fn the_counter_through_to_int32_is_an_index_of_the_region() {
    let or = |e, n| bin(BinaryOp::BitOr, e, Expr::Integer(n));
    let helper = |id, n| {
        let expression = crate::codegen::FactsNumericExpr::from_hir(&or(get(10), n)).unwrap();
        let params = vec![10];
        (
            id,
            crate::codegen::FactsNumericFunction { params, expression },
        )
    };
    let call = |id, arg| Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(id)),
        args: vec![arg],
        type_args: vec![],
        byte_offset: 0,
        callee_text: None,
    };
    let copy = |i: Expr| {
        Stmt::Expr(Expr::Uint8ArraySet {
            element_offset: 0,
            array: Box::new(get(1)),
            index: Box::new(i.clone()),
            value: Box::new(Expr::Uint8ArrayGet {
                element_offset: 0,
                array: Box::new(get(7)),
                index: Box::new(i),
            }),
        })
    };
    let region = |body: Vec<Stmt>| {
        let mut facts = crate::codegen::ElisionFacts::default();
        for (id, f) in [helper(90, 0), helper(91, 1)] {
            facts.numeric_functions.insert(id, f);
        }
        fast_blocks(&ir_with_facts("Uint8Array", body, facts)).concat()
    };
    let j = |init, mutable| lexical(let_(5, init, mutable));
    for body in [
        vec![copy(or(get(3), 0))],
        vec![j(or(get(3), 0), false), copy(get(5))],
        vec![copy(call(90, get(3)))],
        vec![j(call(90, or(get(3), 0)), false), copy(or(get(5), 0))],
    ] {
        let fast = region(body.clone());
        assert!(fast.contains("store i8"), "{body:?}\n{fast}");
        assert!(!fast.contains("call "), "{body:?}\n{fast}");
    }
    let step = bin(BinaryOp::Add, get(5), Expr::Integer(1));
    for body in [
        vec![copy(or(bin(BinaryOp::Add, get(3), Expr::Integer(1)), 0))],
        vec![copy(or(get(2), 0))],
        vec![copy(or(get(3), 1))],
        vec![copy(call(91, get(3)))],
        vec![
            j(or(get(3), 0), true),
            Stmt::Expr(Expr::LocalSet(5, Box::new(step))),
            copy(get(5)),
        ],
    ] {
        assert_eq!(region(body.clone()), "", "{body:?}");
    }
}

/// A named loop names the copy the region runs, and not the original loop
/// behind its entry tests.
#[test]
fn the_region_of_a_named_loop_carries_its_name() {
    let store = Stmt::Expr(Expr::IndexSet {
        object: Box::new(get(1)),
        index: Box::new(get(20)),
        value: Box::new(get(2)),
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
    });
    let named = Stmt::Labeled {
        label: "named".into(),
        body: Box::new(Stmt::For {
            init: Some(Box::new(lexical(let_(20, Expr::Integer(0), true)))),
            condition: Some(Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Lt,
                left: Box::new(get(20)),
                right: Box::new(get(9)),
            }),
            update: Some(Expr::Update {
                id: 20,
                op: UpdateOp::Increment,
                prefix: false,
            }),
            body: vec![store],
        }),
    };
    let text = ir("Float64Array", vec![named]);
    assert!(text.contains(".operate.named\"}"), "{text}");
    let fast = fast_blocks(&text);
    assert!(!fast.is_empty(), "{text}");
    // The plain copy, and the one for shared storage where there is one.
    let latches: Vec<_> = text.lines().filter(|l| l.contains("!llvm.loop")).collect();
    assert!(!latches.is_empty(), "{text}");
    assert!(
        latches
            .iter()
            .all(|l| l.contains("label %indexed.owner.exit")),
        "{text}"
    );
}

#[test]
fn specialized_byte_stores_inside_transparent_hir_blocks_use_the_same_region() {
    let text = ir(
        "Uint8Array",
        vec![Stmt::If {
            condition: Expr::Bool(true),
            then_branch: vec![Stmt::Expr(Expr::Uint8ArraySet {
                element_offset: 0,
                array: Box::new(get(1)),
                index: Box::new(get(3)),
                value: Box::new(bin(BinaryOp::BitAnd, get(2), Expr::Integer(255))),
            })],
            else_branch: None,
        }],
    );
    assert!(text.contains("indexed.owner.fast"));
}

fn string_code(index: Expr) -> Expr {
    Expr::Call {
        callee: Box::new(Expr::PropertyGet {
            object: Box::new(get(1)),
            property: "charCodeAt".into(),
            byte_offset: 0,
            byte_end: 0,
        }),
        args: vec![index],
        type_args: vec![],
        byte_offset: 0,
        byte_end: 0,
        callee_text: None,
    }
}

#[test]
fn numeric_string_region_admits_conditional_scalar_updates_and_keeps_all_exits() {
    // Loop polls exist only in the shadow lowering.
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let body = vec![
        let_(4, string_code(get(3)), false),
        Stmt::If {
            condition: Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Eq,
                left: Box::new(get(4)),
                right: Box::new(Expr::Integer(59)),
            },
            then_branch: vec![Stmt::Expr(Expr::Update {
                id: 2,
                op: UpdateOp::Increment,
                prefix: false,
            })],
            else_branch: Some(vec![Stmt::Expr(Expr::LocalSet(
                2,
                Box::new(bin(BinaryOp::Sub, get(2), Expr::Integer(1))),
            ))]),
        },
    ];
    let ir = ir("string", body);
    assert!(ir.contains("indexed.string.storage"), "{ir}");
    assert!(ir.contains("indexed.owner.if.end"), "{ir}");
    assert!(ir.contains("indexed.owner.slow"), "{ir}");
    let first_poll = ir
        .find("call void @js_gc_loop_safepoint()")
        .expect("pending GC work must be serviced before string admission");
    let storage = ir.find("indexed.string.heap").unwrap();
    assert!(
        first_poll < storage,
        "the entry poll must precede raw string storage admission: {ir}"
    );
    let fast = ir
        .split("\nindexed.owner.fast.")
        .nth(1)
        .unwrap()
        .split("\nindexed.owner.exit.")
        .next()
        .unwrap();
    assert!(
        !fast.contains("call "),
        "raw storage stays call-free: {fast}"
    );
    assert!(
        ir.contains("PERRY_AGENT_PTRS"),
        "prototype authority must dominate admission: {ir}"
    );
    assert!(
        ir.contains("and i32") && ir.contains(", 4"),
        "raw byte provenance must be validated: {ir}"
    );
}

#[test]
fn string_region_rejects_rebinding_and_calls_before_any_body_effect() {
    for body in [
        vec![
            Stmt::If {
                condition: Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Eq,
                    left: Box::new(string_code(get(3))),
                    right: Box::new(Expr::Integer(59)),
                },
                then_branch: vec![Stmt::Expr(Expr::LocalSet(4, Box::new(Expr::Integer(1))))],
                else_branch: None,
            },
            let_(4, Expr::Integer(0), true),
        ],
        vec![
            Stmt::Expr(Expr::LocalSet(1, Box::new(Expr::Integer(4)))),
            Stmt::Expr(string_code(get(3))),
        ],
        vec![
            Stmt::Expr(string_code(get(3))),
            Stmt::Expr(Expr::Call {
                callee: Box::new(get(2)),
                args: vec![],
                type_args: vec![],
                byte_offset: 0,
                byte_end: 0,
                callee_text: None,
            }),
        ],
        vec![Stmt::If {
            condition: Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Gt,
                left: Box::new(string_code(get(3))),
                right: Box::new(Expr::Integer(0)),
            },
            then_branch: vec![let_(4, Expr::Integer(1), false)],
            else_branch: None,
        }],
    ] {
        assert!(!ir("string", body).contains("indexed.string.storage"));
    }
}

fn string_array_length(index: Expr) -> Expr {
    Expr::PropertyGet {
        object: Box::new(index_get_of(1, index)),
        property: "length".into(),
        byte_offset: 0,
        byte_end: 0,
    }
}
fn index_get_of(a: u32, i: Expr) -> Expr {
    index(a, i)
}
fn string_array() -> Type {
    Type::Array(Box::new(Type::String))
}

// JST slice 4 (F): `lenSum += pieces[i].length` over a declared `string[]`.
#[test]
fn string_array_length_region_scans_the_slots_once_and_stays_call_free() {
    // Loop polls exist only in the shadow lowering.
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let body = vec![Stmt::Expr(Expr::LocalSet(
        2,
        Box::new(bin(BinaryOp::Add, get(2), string_array_length(get(3)))),
    ))];
    let ir = ir_with_param_type(string_array(), body, Default::default());
    assert!(ir.contains("indexed.sarray.scan"), "{ir}");
    assert!(ir.contains("indexed.owner.slow"), "{ir}");
    let admission = ir.find("indexed.sarray.scan").unwrap();
    let first_poll = ir
        .find("call void @js_gc_loop_safepoint()")
        .expect("pending GC work must be serviced before the array is read");
    assert!(
        first_poll < admission,
        "the entry poll must precede the slot scan: {ir}"
    );
    let fast = ir
        .split("\nindexed.owner.fast.")
        .nth(1)
        .unwrap()
        .split("\nindexed.owner.exit.")
        .next()
        .unwrap();
    assert!(
        !fast.contains("call "),
        "the string-array region stays call-free: {fast}"
    );
    // The per-element read is one slot load and one header load.
    assert!(fast.contains("lshr i64"), "slot tag test: {fast}");
}

#[test]
fn string_array_length_region_rejects_stores_and_calls_before_any_body_effect() {
    for body in [
        // The array is rebound in the body.
        vec![
            Stmt::Expr(Expr::LocalSet(1, Box::new(Expr::Integer(4)))),
            Stmt::Expr(string_array_length(get(3))),
        ],
        // A call can run user code between two element reads.
        vec![
            Stmt::Expr(string_array_length(get(3))),
            Stmt::Expr(Expr::Call {
                byte_end: 0,
                callee: Box::new(get(2)),
                args: vec![],
                type_args: vec![],
                byte_offset: 0,
                callee_text: None,
            }),
        ],
        // An element store.
        vec![Stmt::Expr(Expr::IndexSet {
            object: Box::new(get(1)),
            index: Box::new(get(3)),
            value: Box::new(Expr::String("x".into())),
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })],
    ] {
        let ir = ir_with_param_type(string_array(), body, Default::default());
        assert!(!ir.contains("indexed.sarray.scan"), "{ir}");
    }
}

// ---- R-REGION-SHAPE / R-TA-KIND (TYPEDARR1)

fn fast_blocks(ir: &str) -> Vec<String> {
    let mut out = Vec::new();
    for function in ir.split("\ndefine") {
        let Some(start) = function.find("\nindexed.owner.fast.") else {
            continue;
        };
        let fast_label = function[start + 1..]
            .lines()
            .next()
            .unwrap()
            .trim_end_matches(':')
            .to_owned();
        if !function[..start].contains(&format!("label %{fast_label}")) {
            continue;
        }
        let mut blocks = std::collections::BTreeMap::<String, String>::new();
        let mut current = String::new();
        for line in function.lines() {
            if !line.starts_with(' ') && line.ends_with(':') {
                current = line.trim_end_matches(':').to_owned();
            } else {
                blocks
                    .entry(current.clone())
                    .or_default()
                    .push_str(&format!("{line}\n"));
            }
        }
        let mut pending = vec![fast_label];
        let mut seen = std::collections::BTreeSet::new();
        let mut fast = String::new();
        while let Some(label) = pending.pop() {
            if label.starts_with("indexed.owner.exit.") || !seen.insert(label.clone()) {
                continue;
            }
            let Some(block) = blocks.get(&label) else {
                continue;
            };
            for edge in block.split("label %").skip(1) {
                pending.push(
                    edge.chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '.' || *c == '_')
                        .collect(),
                );
            }
            fast.push_str(block);
        }
        assert!(
            !fast.contains("@js_"),
            "no runtime call inside the region:\n{fast}"
        );
        assert!(
            function.contains("for.indexed_owner_slow"),
            "the original loop stays as the miss path"
        );
        out.push(fast);
    }
    out
}
fn store_at(a: u32, i: Expr, v: Expr) -> Stmt {
    Stmt::Expr(Expr::IndexSet {
        object: Box::new(get(a)),
        index: Box::new(i),
        value: Box::new(v),
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
    })
}
fn cmp(op: CompareOp, l: Expr, r: Expr) -> Expr {
    Expr::Compare {
        byte_offset: 0,
        op,
        left: Box::new(l),
        right: Box::new(r),
    }
}
fn cond(c: Expr, a: Expr, b: Expr) -> Expr {
    Expr::Conditional {
        condition: Box::new(c),
        then_expr: Box::new(a),
        else_expr: Box::new(b),
        byte_offset: 0,
    }
}
fn u8_owner(id: u32, len: u32) -> crate::codegen::ElisionFacts {
    let mut facts = crate::codegen::ElisionFacts::default();
    facts.indexed_owners.insert(
        id,
        crate::codegen::FactsIndexedOwner {
            kind: 1,
            min_len: len,
            exact_len: Some(len),
            fixed_len: None,
            entry_born: true,
            allocations: vec![format!("birth:{id}")],
            named: false,
        },
    );
    facts
}
/// `a[v3] = scale`.
fn plain_store() -> Vec<Stmt> {
    vec![store_at(1, get(3), get(2))]
}

#[test]
fn inclusive_bound_runs_the_extent_bound_plus_one() {
    // Static `v3 <= 3`: the extent 4 is static.
    let ir = ir_loop(
        Type::Named("Uint8Array".into()),
        Expr::Integer(0),
        CompareOp::Le,
        Expr::Integer(3),
        plain_store(),
        Default::default(),
    );
    assert_eq!(
        fast_blocks(&ir).len(),
        1,
        "`<=` with a static bound admitted"
    );
    // Dynamic `v3 <= hi`: `hi + 1` is guarded as an exact extent at entry.
    let ir = ir_loop(
        Type::Named("Uint8Array".into()),
        Expr::Integer(0),
        CompareOp::Le,
        get(9),
        plain_store(),
        Default::default(),
    );
    assert_eq!(
        fast_blocks(&ir).len(),
        1,
        "`<=` with an input bound admitted"
    );
    assert!(
        ir.contains("fadd double") && ir.contains("1.0"),
        "extent = bound + 1"
    );
}

#[test]
fn inclusive_bound_over_a_live_length_is_rejected() {
    let length = Expr::PropertyGet {
        byte_end: 0,
        byte_offset: 0,
        object: Box::new(get(1)),
        property: "length".into(),
    };
    let ir = ir_loop(
        Type::Named("Uint8Array".into()),
        Expr::Integer(0),
        CompareOp::Le,
        length,
        plain_store(),
        Default::default(),
    );
    assert!(
        fast_blocks(&ir).is_empty(),
        "`i <= a.length` reaches past the end"
    );
}

#[test]
fn an_invariant_start_of_unknown_sign_is_guarded_at_entry() {
    let ir = ir_loop(
        Type::Named("Uint8Array".into()),
        get(8),
        CompareOp::Lt,
        get(9),
        plain_store(),
        Default::default(),
    );
    assert_eq!(fast_blocks(&ir).len(), 1, "input start admitted");
    assert!(
        ir.contains("icmp sge i32"),
        "the start is admitted only as an integer >= 0"
    );
    // A start written in the body is not invariant: no region.
    let mut body = plain_store();
    body.push(Stmt::Expr(Expr::LocalSet(8, Box::new(Expr::Integer(1)))));
    let ir = ir_loop(
        Type::Named("Uint8Array".into()),
        get(8),
        CompareOp::Lt,
        get(9),
        body,
        Default::default(),
    );
    assert!(
        fast_blocks(&ir).is_empty(),
        "a body-written start is rejected"
    );
}

#[test]
fn a_math_min_bound_is_one_entry_fold() {
    let ir = ir_loop(
        Type::Named("Uint8Array".into()),
        get(8),
        CompareOp::Le,
        Expr::MathMin(vec![get(9), Expr::Integer(0xffff)]),
        plain_store(),
        Default::default(),
    );
    let fast = fast_blocks(&ir);
    assert_eq!(fast.len(), 1, "Math.min bound admitted");
    assert!(ir.contains("@llvm.minimum.f64("), "NaN/-0 exact fold");
    assert!(
        !fast[0].contains("@llvm.minimum.f64("),
        "folded once, at entry"
    );
    // A bound depending on the counter is not invariant.
    let ir = ir_loop(
        Type::Named("Uint8Array".into()),
        Expr::Integer(0),
        CompareOp::Lt,
        Expr::MathMin(vec![get(3), Expr::Integer(4)]),
        plain_store(),
        Default::default(),
    );
    assert!(
        fast_blocks(&ir).is_empty(),
        "counter-dependent Math.min bound rejected"
    );
    // An unresolved namespace pair is a call: rejected.
    let pair = cond(
        Expr::NamespacePatched("Math".into()),
        Expr::Call {
            byte_end: 0,
            callee: Box::new(get(2)),
            args: vec![get(9)],
            type_args: vec![],
            byte_offset: 0,
            callee_text: None,
        },
        Expr::MathMin(vec![get(9), Expr::Integer(0xffff)]),
    );
    let ir = ir_loop(
        Type::Named("Uint8Array".into()),
        Expr::Integer(0),
        CompareOp::Le,
        pair,
        plain_store(),
        Default::default(),
    );
    assert!(fast_blocks(&ir).is_empty(), "namespace pair rejected");
}

#[test]
fn a_conditional_body_is_a_select_without_runtime_exits() {
    // a[v3] = scale === 4 ? a[v3] | 4 : scale
    let value = cond(
        cmp(CompareOp::Eq, get(2), Expr::Integer(4)),
        bin(BinaryOp::BitOr, index(1, get(3)), Expr::Integer(4)),
        get(2),
    );
    let ir = ir_loop(
        Type::Named("Uint8Array".into()),
        get(8),
        CompareOp::Le,
        Expr::MathMin(vec![get(9), Expr::Integer(0xffff)]),
        vec![store_at(1, get(3), value)],
        Default::default(),
    );
    let fast = fast_blocks(&ir);
    assert_eq!(fast.len(), 1, "the tui mark loop shape is admitted");
    assert!(fast[0].contains("select i1"), "the conditional is a select");
    // An arm with a call keeps the original loop.
    let value = cond(
        cmp(CompareOp::Eq, get(2), Expr::Integer(4)),
        Expr::Call {
            byte_end: 0,
            callee: Box::new(get(2)),
            args: vec![],
            type_args: vec![],
            byte_offset: 0,
            callee_text: None,
        },
        get(2),
    );
    let ir = ir_loop(
        Type::Named("Uint8Array".into()),
        Expr::Integer(0),
        CompareOp::Lt,
        Expr::Integer(4),
        vec![store_at(1, get(3), value)],
        Default::default(),
    );
    assert!(fast_blocks(&ir).is_empty(), "a call arm is rejected");
    // A non-comparison condition (any value's truthiness) is rejected.
    let ir = ir_loop(
        Type::Named("Uint8Array".into()),
        Expr::Integer(0),
        CompareOp::Lt,
        Expr::Integer(4),
        vec![store_at(
            1,
            get(3),
            cond(get(2), Expr::Integer(1), Expr::Integer(2)),
        )],
        Default::default(),
    );
    assert!(fast_blocks(&ir).is_empty(), "truthiness condition rejected");
}

#[test]
fn a_proven_owner_selects_the_kind_of_an_unannotated_binding() {
    // JS: no declaration. Without a fact, nothing selects a width.
    let unproven = ir_loop(
        Type::Any,
        Expr::Integer(0),
        CompareOp::Lt,
        Expr::Integer(4),
        plain_store(),
        Default::default(),
    );
    assert!(
        fast_blocks(&unproven).is_empty(),
        "no fact, no declaration: no region"
    );
    let mut facts = u8_owner(1, 4);
    facts.number_inputs.insert(2);
    let proven = ir_loop(
        Type::Any,
        Expr::Integer(0),
        CompareOp::Lt,
        Expr::Integer(4),
        plain_store(),
        facts,
    );
    let fast = fast_blocks(&proven);
    let labels: std::collections::BTreeSet<_> = proven
        .lines()
        .filter(|l| !l.starts_with(' ') && l.ends_with(':'))
        .map(|l| l.trim_end_matches(|c: char| c == ':' || c.is_ascii_digit() || c == '.'))
        .collect();
    assert_eq!(
        fast.len(),
        1,
        "the fact selects the Uint8Array width: {labels:?}"
    );
    assert!(fast[0].contains("store i8"), "byte lane store");
    assert!(
        !proven.contains("indexed.owner.admitted"),
        "owner, extent and number input are all proven: no entry test"
    );
    assert!(
        proven.contains("indexed.owner.attached"),
        "the birth extent still needs the live length (a detach clears it)"
    );
    // A lying annotation loses to the fact: the fact's width is used.
    let mut facts = u8_owner(1, 4);
    facts.number_inputs.insert(2);
    let ir = ir_loop(
        Type::Named("Float64Array".into()),
        Expr::Integer(0),
        CompareOp::Lt,
        Expr::Integer(4),
        plain_store(),
        facts,
    );
    let fast = fast_blocks(&ir);
    assert!(fast[0].contains("store i8") && !fast[0].contains("store double"));
}

#[test]
fn proven_clamped_and_bigint_owners_keep_their_stores_out_of_the_region() {
    for kind in [8u8, 9, 10] {
        let mut facts = u8_owner(1, 4);
        facts.indexed_owners.get_mut(&1).unwrap().kind = kind;
        facts.number_inputs.insert(2);
        let ir = ir_loop(
            Type::Any,
            Expr::Integer(0),
            CompareOp::Lt,
            Expr::Integer(4),
            plain_store(),
            facts,
        );
        assert!(
            fast_blocks(&ir).is_empty(),
            "kind {kind}: store stays semantic"
        );
    }
}

/// `a[v3] = a[v3] + scale` (not a fill: no earlier loop tier takes it).
fn add_store() -> Vec<Stmt> {
    vec![store_at(
        1,
        get(3),
        bin(BinaryOp::Add, index(1, get(3)), get(2)),
    )]
}
#[test]
fn an_assign_init_loop_is_admitted_only_as_a_proof_only_region() {
    let assign = |start: Expr, facts| {
        ir_loop_init(
            Type::Named("Uint8Array".into()),
            start,
            CompareOp::Lt,
            Expr::Integer(4),
            add_store(),
            facts,
            true,
        )
    };
    // Owner, extent, start, window and the stored input all proven: the
    // region has no entry check, and the exit writes the extent into v3.
    let mut proven = u8_owner(1, 4);
    proven.number_inputs.insert(2);
    let ir = assign(Expr::Integer(0), proven.clone());
    assert_eq!(fast_blocks(&ir).len(), 1, "proof-only assign-init region");
    assert!(
        !ir.contains("indexed.owner.admitted"),
        "no entry check, so the original copy is unreachable"
    );
    // The same loop without the facts would need entry checks: not admitted
    // for an assign init (no guarded copy), still admitted for a `let` init.
    let ir = assign(Expr::Integer(0), Default::default());
    assert!(
        fast_blocks(&ir).is_empty(),
        "a guarded assign-init region is refused"
    );
    let ir = ir_loop(
        Type::Named("Uint8Array".into()),
        Expr::Integer(0),
        CompareOp::Lt,
        Expr::Integer(4),
        add_store(),
        Default::default(),
    );
    assert_eq!(
        fast_blocks(&ir).len(),
        1,
        "a `let` init keeps its guarded region"
    );
    // A start of unknown sign needs an entry check: refused.
    let ir = assign(get(8), proven.clone());
    assert!(fast_blocks(&ir).is_empty(), "an unproven start is refused");
    // A start that reads the counter is not invariant: refused.
    let ir = assign(bin(BinaryOp::Add, get(3), Expr::Integer(0)), proven);
    assert!(
        fast_blocks(&ir).is_empty(),
        "a self-reading start is refused"
    );
}

/// `b[x & m]` with an invariant local `m`: every index is in `0..=m` once the
/// entry has proved `m` no negative int32. A mask the body writes has no
/// window.
#[test]
fn an_index_masked_by_an_invariant_local_is_admitted_at_entry() {
    let masked = |swap: bool| {
        let x = index(1, get(3));
        let e = if swap {
            bin(BinaryOp::BitAnd, get(2), x)
        } else {
            bin(BinaryOp::BitAnd, x, get(2))
        };
        store_at(1, get(3), index(7, e))
    };
    for swap in [false, true] {
        let ir = ir("Uint8Array", vec![masked(swap)]);
        assert_eq!(fast_blocks(&ir).len(), 1, "swap {swap}: region entered");
        assert!(
            region_preheader(&ir).contains("icmp sge i64"),
            "swap {swap}: a negative mask runs the original loop:\n{ir}"
        );
    }
    let step = bin(BinaryOp::Add, get(2), Expr::Integer(1));
    let ir = ir(
        "Uint8Array",
        vec![masked(false), Stmt::Expr(Expr::LocalSet(2, Box::new(step)))],
    );
    assert!(fast_blocks(&ir).is_empty(), "a written mask has no window");
}

/// `outer(a, m) { return () => { for (let v3 = 0; v3 < 4; v3++) a[v3] = a[v3 & m]; } }`,
/// where the closure writes `m` after the loop when `writes`.
fn captured_loop_ir(writes: bool) -> String {
    let param = |id, name: &str, ty| Param {
        byte_offset: 0,
        id,
        name: name.into(),
        ty,
        default: None,
        decorators: vec![],
        is_rest: false,
        optional: false,
        arguments_object: None,
    };
    let source = index(1, bin(BinaryOp::BitAnd, get(3), get(2)));
    let mut body = vec![Stmt::For {
        init: Some(Box::new(let_(3, Expr::Integer(0), true))),
        condition: Some(cmp(CompareOp::Lt, get(3), Expr::Integer(4))),
        update: Some(Expr::Update {
            id: 3,
            op: UpdateOp::Increment,
            prefix: false,
        }),
        body: vec![store_at(1, get(3), source)],
    }];
    if writes {
        body.push(Stmt::Expr(Expr::LocalSet(2, Box::new(Expr::Integer(1)))));
    }
    let closure = Expr::Closure {
        type_params: vec![],
        byte_offset: 0,
        func_id: 2,
        params: vec![],
        return_type: Type::Any,
        body,
        captures: vec![1, 2],
        mutable_captures: if writes { vec![2] } else { vec![] },
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: true,
        is_async: false,
        is_generator: false,
        is_strict: true,
    };
    let mut m = Module::new("indexed_owner_capture");
    m.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "outer".into(),
        type_params: vec![],
        params: vec![
            param(1, "a", Type::Named("Uint8Array".into())),
            param(2, "m", Type::Any),
        ],
        return_type: Type::Any,
        body: vec![Stmt::Return(Some(closure), 0)],
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    let options = crate::CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    String::from_utf8(crate::compile_module(&m, options).unwrap()).unwrap()
}

/// R-REGION-CAPTURE: a closure reads its captured receiver and mask at entry.
/// A captured binding that some code writes lives in a box and is refused.
#[test]
fn a_region_reads_unboxed_captures_only() {
    assert_eq!(fast_blocks(&captured_loop_ir(false)).len(), 1);
    assert!(fast_blocks(&captured_loop_ir(true)).is_empty());
}

/// The plain-owner state mask of `byte_cell::plain_owner`: the role bits,
/// OUT_OF_LINE, RESIZABLE and DETACHED.
const PLAIN_OWNER_MASK: u64 = 0xe0 | (1 << 23) | (1 << 24) | (1 << 30);

/// The preheader of the region of `ir`'s one admitted function: every line
/// before its fast block.
fn region_preheader(ir: &str) -> String {
    ir.split("\ndefine")
        .find(|f| f.contains("\nindexed.owner.fast."))
        .map(|f| f[..f.find("\nindexed.owner.fast.").unwrap()].to_owned())
        .expect("an admitted region")
}

/// R-REGION-VIEW: a declared (unproven) receiver may be a view over an
/// ArrayBuffer. The region admits an owner of the kind, or a fixed-length
/// view of the kind (the view brand, whose type compare also rejects a
/// length-tracking view) over a plain owner (neither resizable, detached
/// nor a native arena), and enters a call-free copy.
#[test]
fn a_declared_receiver_admits_a_fixed_length_view_of_a_plain_owner() {
    for (kind, k) in [
        ("Uint8Array", 1u8),
        ("Int16Array", 2),
        ("Uint32Array", 5),
        ("Float64Array", 7),
    ] {
        let ir = ir(kind, rmw());
        assert_eq!(fast_blocks(&ir).len(), 1, "{kind}: region entered");
        let pre = region_preheader(&ir);
        let brand = crate::expr::byte_cell::brand_for_kind(k);
        let view = (brand | crate::runtime_abi::BYTES_TYPE_VIEW) as u64;
        assert!(
            pre.lines()
                .any(|l| l.contains("icmp eq i64") && l.trim_end().ends_with(&format!(", {view}"))),
            "{kind}: the view brand is admitted:\n{pre}"
        );
        assert!(
            pre.contains(&format!(", {PLAIN_OWNER_MASK}")),
            "{kind}: the view's owner must be plain:\n{pre}"
        );
        // 18: a native arena misses. 15: a SharedArrayBuffer selects the copy.
        for special in [15, 18] {
            assert!(
                pre.lines().any(|l| l.contains("icmp eq i64")
                    && l.trim_end().ends_with(&format!(", {special}"))),
                "{kind}: shared and arena owners are told apart:\n{pre}"
            );
        }
        assert!(
            pre.contains(&format!(", {}", (1u64 << 16) | (1 << 24) | (1 << 30))),
            "{kind}: frozen, resizable and detached cells miss:\n{pre}"
        );
    }
}

/// A `Buffer` argument enters the region of a declared `Uint8Array`, as an
/// owner and as a view. No other declared width admits one.
#[test]
fn a_declared_uint8array_also_admits_a_node_buffer() {
    let buffer = crate::runtime_abi::GC_TYPE_BUFFER;
    let view = buffer | crate::runtime_abi::BYTES_TYPE_VIEW;
    let compares = |pre: &str, brand: u8| {
        pre.lines()
            .any(|l| l.contains("icmp eq i64") && l.trim_end().ends_with(&format!(", {brand}")))
    };
    for (kind, admitted) in [("Uint8Array", true), ("Int8Array", false)] {
        let ir = ir(kind, rmw());
        assert_eq!(fast_blocks(&ir).len(), 1, "{kind}: region entered");
        let pre = region_preheader(&ir);
        assert_eq!(compares(&pre, buffer), admitted, "{kind}: owner:\n{pre}");
        assert_eq!(compares(&pre, view), admitted, "{kind}: view:\n{pre}");
    }
}

/// Negative control: `PERRY_REGION_VIEWS=0` admits only the owner brand at
/// a declared receiver, as before views reached the region.
#[test]
fn region_views_off_switch_admits_owners_only() {
    // SAFETY: each test runs in its own process (`panic-abort-tests`).
    unsafe { std::env::set_var("PERRY_REGION_VIEWS", "0") };
    let ir = ir("Uint32Array", rmw());
    let pre = region_preheader(&ir);
    let view =
        (crate::expr::byte_cell::brand_for_kind(5) | crate::runtime_abi::BYTES_TYPE_VIEW) as u64;
    assert!(
        !pre.lines()
            .any(|l| l.contains("icmp eq i64") && l.trim_end().ends_with(&format!(", {view}"))),
        "no view admission:\n{pre}"
    );
    assert!(!pre.contains(&format!(", {PLAIN_OWNER_MASK}")), "{pre}");
}

/// A masked read of a declared typed array is the region's: the
/// packed-Array tiers, whose typed-array copies send a view to the
/// per-access loop, are not tried first.
#[test]
fn a_declared_typed_array_loop_takes_the_region_before_the_packed_tiers() {
    let body = vec![store_at(
        7,
        get(3),
        index(1, bin(BinaryOp::BitAnd, get(3), Expr::Integer(3))),
    )];
    let ir = ir("Int32Array", body.clone());
    assert_eq!(fast_blocks(&ir).len(), 1, "region entered:\n{ir}");
    assert!(!ir.contains("packed_f64_range"), "no packed tier:\n{ir}");
}

/// A `.length` bound over a declared receiver: an owner without a bag links
/// nothing and a view without one links its owner; either passes the bag
/// test, nothing else does.
#[test]
fn a_length_bound_admits_an_unbagged_view() {
    let ir = ir_loop(
        Type::Named("Uint16Array".into()),
        Expr::Integer(0),
        CompareOp::Lt,
        Expr::PropertyGet {
            byte_offset: 0,
            byte_end: 0,
            object: Box::new(get(1)),
            property: "length".into(),
        },
        rmw(),
        Default::default(),
    );
    assert_eq!(fast_blocks(&ir).len(), 1, "region entered:\n{ir}");
    let pre = region_preheader(&ir);
    let link = format!(", {}", crate::runtime_abi::BYTES_LINK);
    let tested = pre
        .lines()
        .skip_while(|l| !(l.contains("add i64") && l.ends_with(&link)));
    let tested: Vec<_> = tested.collect();
    assert!(
        tested
            .iter()
            .any(|l| l.contains("icmp eq i64") && l.ends_with(", 0"))
            && tested.iter().any(|l| l.contains("or i1")),
        "no-bag test is link == 0 or link == owner:\n{pre}"
    );
}

/// The text of the region copy whose first block is labelled `prefix...`.
fn copy_block<'a>(ir: &'a str, prefix: &str) -> &'a str {
    let start = ir
        .find(&format!("\n{prefix}"))
        .unwrap_or_else(|| panic!("no {prefix} block:\n{ir}"));
    let body = &ir[start + 1..];
    &body[..body.find("\n\n").unwrap_or(body.len())]
}

/// The copy that starts at `label`, with the blocks converting a value to an
/// int32 splits it into (x86-64; Apple arm64 converts in one instruction).
fn with_conversions(ir: &str, label: &str) -> String {
    let start = ir.find(&format!("\n{label}")).expect("the copy") + 1;
    let mut lines = ir[start..].lines();
    let first = lines.next().expect("its label");
    let rest =
        lines.take_while(|l| l.starts_with("toint32.") || l.is_empty() || l.starts_with(' '));
    std::iter::once(first)
        .chain(rest)
        .collect::<Vec<_>>()
        .join("\n")
}

/// R-SAB-VIEW: a declared receiver may be a view over a SharedArrayBuffer.
/// The loop has a second copy for it: the same instructions with every lane
/// `unordered`, while the copy for private storage keeps plain lanes.
#[test]
fn shared_storage_runs_its_own_copy_with_unordered_lanes() {
    for (kind, ty, align) in [
        ("Uint8Array", "i8", 1),
        ("Int16Array", "i16", 2),
        ("Uint32Array", "i32", 4),
        ("Float32Array", "float", 4),
        ("Float64Array", "double", 8),
    ] {
        let ir = ir(kind, rmw());
        let fast = copy_block(&ir, "indexed.owner.fast.");
        let shared = with_conversions(&ir, "indexed.owner.shared.");
        assert!(!fast.contains("atomic"), "{kind}: plain copy:\n{fast}");
        assert!(fast.contains(&format!("load {ty}, ptr")), "{kind}:\n{fast}");
        for access in [
            format!("load atomic {ty}, ptr "),
            format!("store atomic {ty} "),
        ] {
            assert!(shared.contains(&access), "{kind}: {access}:\n{shared}");
        }
        let lanes = shared
            .matches(&format!(" unordered, align {align}"))
            .count();
        assert_eq!(lanes, 2, "{kind}: load and store:\n{shared}");
        assert!(
            !shared.contains("@js_"),
            "{kind}: no runtime call:\n{shared}"
        );
    }
}

/// Negative control: `PERRY_SAB_VIEWS=0` refuses shared owners again and
/// emits no second copy.
#[test]
fn sab_views_off_switch_emits_one_copy() {
    // SAFETY: each test runs in its own process (`panic-abort-tests`).
    unsafe { std::env::set_var("PERRY_SAB_VIEWS", "0") };
    let ir = ir("Uint32Array", rmw());
    assert_eq!(fast_blocks(&ir).len(), 1);
    assert!(!ir.contains("\nindexed.owner.shared."), "{ir}");
    assert!(!ir.contains(" unordered, align 4"), "{ir}");
    let pre = region_preheader(&ir);
    let shared = pre
        .lines()
        .position(|l| l.contains("icmp eq i64") && l.trim_end().ends_with(", 15"))
        .expect("the shared test");
    let refused = pre
        .lines()
        .skip(shared)
        .take(2)
        .any(|l| l.contains("or i1"));
    assert!(refused, "shared or arena is refused:\n{pre}");
}

/// A receiver the facts prove an owner is never a view: one copy.
#[test]
fn a_proven_owner_has_no_shared_copy() {
    let ir = ir_with_facts("Uint8Array", rmw(), u8_owner(1, 4));
    assert_eq!(fast_blocks(&ir).len(), 1);
    assert!(!ir.contains("\nindexed.owner.shared."), "{ir}");
}

/// `const k = a[i & 3] & 1; b[k] = k`: one source read is one load, although
/// `k` is used as an index and as a value. Two loads of shared storage could
/// see two values.
#[test]
fn an_index_read_from_an_element_is_read_once() {
    let read = index(1, bin(BinaryOp::BitAnd, get(3), Expr::Integer(3)));
    let body = vec![
        let_(20, bin(BinaryOp::BitAnd, read, Expr::Integer(1)), false),
        store_at(7, get(20), get(20)),
    ];
    let ir = ir("Uint32Array", body);
    assert_eq!(fast_blocks(&ir).len(), 1, "region entered:\n{ir}");
    let shared = copy_block(&ir, "indexed.owner.shared.");
    let loads = shared.matches("load atomic i32").count();
    assert_eq!(loads, 1, "one read of a[i & 3]:\n{shared}");
}

/// The type bytes the owner checks of `ir` accept, in ascending order.
fn accepted_brands(ir: &str) -> Vec<u8> {
    let mask = (0xffu64 | (1 << 16) | (1 << 24) | (1 << 30)).to_string();
    let mut brands = Vec::new();
    for line in ir.lines().filter(|l| l.ends_with(&format!(", {mask}"))) {
        let value = line.trim().split(' ').next().unwrap();
        let test = format!("icmp eq i64 {value}, ");
        let brand = ir.lines().find_map(|l| l.split_once(&test)).unwrap().1;
        brands.push(brand.trim().parse().unwrap());
    }
    brands.sort_unstable();
    brands
}

/// A check build accepts each brand a proven owner of the kind can have and
/// stops on every other. `Buffer.alloc` is a kind 1 owner with its own brand.
#[test]
fn check_mode_accepts_the_brands_of_a_proven_owner_and_no_other() {
    // SAFETY: each test runs in its own process (`panic-abort-tests`).
    unsafe { std::env::set_var("PERRY_VERIFY_FACTS", "1") };
    for (name, kind) in [
        ("Int8Array", 0u8),
        ("Uint8Array", 1),
        ("Int16Array", 2),
        ("Uint32Array", 5),
        ("Float32Array", 6),
        ("Float64Array", 7),
    ] {
        let mut facts = u8_owner(1, 4);
        facts.indexed_owners.get_mut(&1).unwrap().kind = kind;
        let ir = ir_with_facts(name, rmw(), facts);
        let own = crate::expr::byte_cell::brand_for_kind(kind);
        let expected = match kind {
            1 => vec![own, crate::runtime_abi::GC_TYPE_BUFFER],
            _ => vec![own],
        };
        assert_eq!(accepted_brands(&ir), expected, "{name}:\n{ir}");
        assert_eq!(fast_blocks(&ir).len(), 1, "{name}: region entered");
        assert!(ir.contains("indexed.owner.verify_miss"), "{name}:\n{ir}");
    }
}

/// Negative control: a normal build does not test a proven owner's brand.
#[test]
fn a_normal_build_does_not_test_a_proven_owner_brand() {
    let ir = ir_with_facts("Uint8Array", rmw(), u8_owner(1, 4));
    assert_eq!(fast_blocks(&ir).len(), 1);
    assert!(accepted_brands(&ir).is_empty(), "{ir}");
}
