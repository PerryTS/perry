//! R-TA-HOLD (`expr::ta_hold`), checked on the emitted IR of
//! `scan(b: Uint8Array, n) { let s = 0, i = 0; while (i < n) { s = s + b[i] + b[i]; ..; i = i + 1 } return s }`
//! with both reads proven (R-TA-SITE): the loop computes the hold at its
//! entry, every collecting call inside it (the poll, the slow exits) is
//! followed by the refresh, and every reason to refuse a hold refuses it.
use super::{body, function, param};
use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::compile_module;
use perry_hir::types::Type;
use perry_hir::{
    ArgumentsObjectMeta, BinaryOp, CompareOp, Expr, Module, ModuleInitKind, Param, Stmt,
};

const READ_A: u32 = 31;
const READ_B: u32 = 33;
const STORE: u32 = 35;

fn ir(module: &Module) -> String {
    let mut elision = ElisionFacts::default();
    elision.ta_elements.insert(READ_A, 1);
    elision.ta_elements.insert(READ_B, 1);
    elision.ta_elements.insert(STORE, 1);
    let mut opts = crate::expr::class_field_barrier_tests::ir_opts();
    opts.program_facts = ProgramFactsView {
        elision: std::sync::Arc::new(elision),
        ..Default::default()
    };
    String::from_utf8(compile_module(module, opts).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

fn read(offset: u32) -> Expr {
    read_at(offset, 4)
}

fn read_at(offset: u32, key: u32) -> Expr {
    Expr::IndexGet {
        element_offset: offset,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(1)),
        index: Box::new(Expr::LocalGet(key)),
    }
}

fn add(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        op: BinaryOp::Add,
        left: Box::new(left),
        right: Box::new(right),
        byte_offset: 0,
    }
}

fn let_number(id: u32, name: &str) -> Stmt {
    Stmt::Let {
        lexical: true,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Number,
        mutable: true,
        init: Some(Expr::Number(0.0)),
    }
}

/// `scan` with `extra` statements at the start of the loop body, `reads`
/// proven reads of `b` per iteration, and the function flags of `tweak`.
fn scan(
    extra: Vec<Stmt>,
    reads: &[u32],
    params: Vec<Param>,
    tweak: impl FnOnce(&mut perry_hir::Function),
) -> Module {
    let mut sum = Expr::LocalGet(5);
    for offset in reads {
        sum = add(sum, read(*offset));
    }
    let mut loop_body = extra;
    loop_body.push(Stmt::Expr(Expr::LocalSet(5, Box::new(sum))));
    loop_body.push(Stmt::Expr(Expr::LocalSet(
        4,
        Box::new(add(Expr::LocalGet(4), Expr::Number(1.0))),
    )));
    let mut f = function(
        10,
        "scan",
        params,
        vec![
            let_number(5, "s"),
            let_number(4, "i"),
            Stmt::While {
                condition: Expr::Compare {
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(4)),
                    right: Box::new(Expr::LocalGet(2)),
                    byte_offset: 0,
                },
                body: loop_body,
            },
            Stmt::Return(Some(Expr::LocalGet(5)), 0),
        ],
    );
    tweak(&mut f);
    let effect = function(11, "effect", Vec::new(), vec![Stmt::Return(None, 0)]);
    let mut m = Module::new("ta_hold.ts");
    m.functions = vec![f, effect];
    m.init_kind = ModuleInitKind::Eager;
    m
}

fn params() -> Vec<Param> {
    vec![
        param(1, "b", Type::Named("Uint8Array".to_string())),
        param(2, "n", Type::Number),
    ]
}

fn held(module: &Module) -> bool {
    let ir = ir(module);
    let f = body(&ir, "scan");
    f.contains("; ta.hold.entry")
}

#[test]
fn a_proven_loop_holds_and_refreshes_after_every_collecting_call() {
    // Loop polls exist only in the shadow lowering.
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    // A read keyed by the parameter `n`, which may be any value, keeps its
    // runtime exit; one keyed by the counter misses inline (R-TA-KEY-EXACT).
    let extra = vec![Stmt::Expr(read_at(READ_A, 2))];
    let ir = ir(&scan(extra, &[READ_A, READ_B], params(), |_| {}));
    let f = body(&ir, "scan");
    assert!(
        f.contains("; ta.hold.entry"),
        "no hold at the loop entry:\n{f}"
    );
    let lines: Vec<&str> = f.lines().collect();
    let entry = lines
        .iter()
        .position(|l| l.contains("; ta.hold.entry"))
        .expect("entry");
    let mut collecting = 0;
    for (i, line) in lines.iter().enumerate().skip(entry) {
        let call = line.contains("call ")
            && (line.contains("@js_gc_loop_safepoint") || line.contains("@js_dyn_index_get"));
        if !call {
            continue;
        }
        collecting += 1;
        assert!(
            lines[i + 1..]
                .iter()
                .take(3)
                .any(|l| l.contains("; ta.hold.refresh")),
            "a collecting call in the live loop is not refreshed:\n{line}\n{f}"
        );
    }
    assert!(
        collecting >= 2,
        "expected the poll and the slow exits in the loop:\n{f}"
    );
}

/// R-TA-HOLD-EMPTY: the cell a non-owner addresses is one constant of the
/// module, so a function with a hold zeroes nothing at its entry.
#[test]
fn the_empty_cell_is_a_constant_of_the_module() {
    let ir = ir(&scan(Vec::new(), &[READ_A, READ_B], params(), |_| {}));
    let cell = ir
        .lines()
        .find(|l| l.starts_with("@perry_ta_hold_empty_"))
        .unwrap_or_else(|| panic!("no empty cell:\n{ir}"));
    assert!(
        cell.ends_with("= internal constant [64 x i8] zeroinitializer, align 8"),
        "{cell}"
    );
    let name = cell.split(' ').next().expect("name");
    let f = body(&ir, "scan");
    assert!(f.contains(&format!("ptrtoint ptr {name} to i64")), "{f}");
    assert!(!f.contains("[64 x i8]"), "a cell in the frame:\n{f}");
}

/// The region proof (`ta_hold::prove_region`) runs on the emitted IR: a raw
/// collecting call line put into a live region with no refresh behind it
/// gives the hold back. The body still compiles, and computes the pair in
/// front of every read of its slots, with no call in between.
#[test]
fn a_region_the_proof_refuses_is_given_back() {
    let module = scan(Vec::new(), &[READ_A, READ_B], params(), |_| {});
    let back = "; ta.hold.given_back";
    let proven = ir(&module);
    assert!(!body(&proven, "scan").contains(back), "{proven}");
    crate::expr::ta_hold::INJECT_RAW_CALL.with(|c| c.set(true));
    let ir = ir(&module);
    crate::expr::ta_hold::INJECT_RAW_CALL.with(|c| c.set(false));
    let f = body(&ir, "scan");
    let lines: Vec<&str> = f.lines().map(str::trim).collect();
    // The entry computation stores the length, then the base.
    let entry = lines
        .iter()
        .position(|l| *l == "; ta.hold.entry")
        .expect("entry");
    let slots: Vec<&str> = lines[entry..]
        .iter()
        .filter_map(|l| l.strip_prefix("store "))
        .take(2)
        .map(|l| l.split_once(", ptr ").expect("a store").1)
        .map(|l| l.split([',', ' ']).next().expect("a slot"))
        .collect();
    let mut reads = 0;
    let mut fresh = false;
    for line in &lines {
        // A label starts a block; a call may write the binding.
        let call = line.contains("call ") && !line.contains("@llvm.") && !line.contains(" asm ");
        if line.ends_with(':') || call {
            fresh = false;
        }
        fresh |= *line == back;
        let names = |slot: &&str| line.split([' ', ',']).any(|w| w == *slot);
        if line.contains(" = load ") && slots.iter().any(names) {
            reads += 1;
            assert!(fresh, "read without a computation: {line}\n{f}");
        }
    }
    assert!(reads >= 4, "{reads} reads of {slots:?}:\n{f}");
}

/// `for (let i = 0; i < n; i++) s = s + b[i];` over a module's `const b`: a
/// call-free region, whose miss path is lowered once in the polling copy and
/// once in the call-free copy. (The second copy admits a parameter itself.)
fn counted() -> Module {
    let number = vec![param(2, "n", Type::Number)];
    let mut module = scan(Vec::new(), &[READ_A], number, |_| {});
    module.init = vec![Stmt::Let {
        lexical: true,
        byte_offset: 0,
        id: 1,
        name: "b".to_string(),
        ty: Type::Named("Uint8Array".to_string()),
        mutable: false,
        init: Some(Expr::Undefined),
    }];
    let Stmt::While {
        condition,
        mut body,
    } = module.functions[0].body.remove(2)
    else {
        panic!("the loop of `scan`");
    };
    body.truncate(1);
    let init = module.functions[0].body.remove(1);
    module.functions[0].body.insert(
        1,
        Stmt::For {
            init: Some(Box::new(init)),
            condition: Some(condition),
            update: Some(Expr::Update {
                id: 4,
                op: perry_hir::UpdateOp::Increment,
                prefix: false,
            }),
            body,
        },
    );
    module
}

/// The blocks of `f` (label, text) whose label starts with `prefix`.
fn blocks<'a>(f: &'a str, prefix: &str) -> Vec<&'a str> {
    f.split("\n\n")
        .filter(|b| b.trim_start().starts_with(prefix))
        .collect()
}

/// Each copy of the loop computes the hold on its own miss path. A copy that
/// did not would read the frame's 0 as the length, and every element would be
/// past the end (`undefined`, R-TA-OOB-QUIET).
#[test]
fn every_copy_of_a_loop_computes_the_hold_its_miss_path_reads() {
    // Loop polls exist only in the shadow lowering.
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let ir = ir(&counted());
    let f = body(&ir, "scan");
    let slow = blocks(f, "indexed.owner.slow.");
    assert_eq!(slow.len(), 2, "two copies of the region:\n{f}");
    for b in slow {
        assert!(b.contains("; ta.hold.entry"), "{b}\n{f}");
    }
    assert_eq!(f.matches("; ta.hold.entry").count(), 2, "{f}");
}

/// A path to a held read that no moved computation covers puts the
/// computation back where the loop starts (`ta_hold::restore_entry`).
#[test]
fn an_uncovered_read_puts_the_computation_back_at_the_entry() {
    // Loop polls exist only in the shadow lowering.
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    crate::expr::ta_hold::SKIP_COPY_ENTRY.with(|c| c.set(true));
    let ir = ir(&counted());
    crate::expr::ta_hold::SKIP_COPY_ENTRY.with(|c| c.set(false));
    let f = body(&ir, "scan");
    let before_the_copies = f.split("nopoll.generic.").next().expect("the entry");
    assert!(before_the_copies.contains("; ta.hold.entry"), "{f}");
    assert_eq!(f.matches("; ta.hold.entry").count(), 2, "{f}");
}

/// A binding with a proven VIEW site (R-TA-VIEW: the receiver may be a
/// `subarray` view) is held as a view hold (R-TA-VIEW-HOLD): the entry
/// computation is inline, and every refresh after a collecting call is one
/// call of the shape's out-of-line helper (a GC leaf with no call in it)
/// whose pair the caller stores (the region proof accepted the function).
#[test]
fn a_view_hold_refreshes_through_its_shape_helper() {
    let module = scan(Vec::new(), &[READ_A, READ_B], params(), |_| {});
    let mut elision = ElisionFacts::default();
    elision.ta_elements.insert(READ_A, 1);
    elision.ta_elements.insert(READ_B, 1);
    elision.ta_view_elements.insert(READ_B);
    let mut opts = crate::expr::class_field_barrier_tests::ir_opts();
    opts.program_facts = ProgramFactsView {
        elision: std::sync::Arc::new(elision),
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, opts).expect("module compiles"))
        .expect("LLVM IR should be UTF-8");
    let f = body(&ir, "scan");
    assert!(
        f.contains("; ta.hold.entry"),
        "a view binding is not held:\n{f}"
    );
    let lines: Vec<&str> = f.lines().collect();
    let mut refreshes = 0;
    for (i, line) in lines.iter().enumerate() {
        if !line.contains("; ta.hold.refresh") {
            continue;
        }
        refreshes += 1;
        let call = lines[i + 1..]
            .iter()
            .take(6)
            .find(|l| l.contains("call ") && !l.contains(" asm "))
            .unwrap_or_else(|| panic!("a view refresh without its helper call:\n{f}"));
        assert!(
            call.contains("call preserve_mostcc <2 x i64> @perry_ta_view_hold_")
                && call.contains("\"gc-leaf-function\""),
            "a view refresh is not the leaf helper call: {call}\n{f}"
        );
    }
    assert!(
        refreshes >= 2,
        "expected the poll and the slow exits refreshed:\n{f}"
    );
    let defs: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("define") && l.contains("@perry_ta_view_hold_"))
        .collect();
    assert_eq!(defs.len(), 1, "one helper per shape:\n{defs:?}");
    let helper = &ir[ir.find(defs[0]).expect("helper")..];
    let helper = &helper[..helper.find("\n}").expect("helper end")];
    assert!(
        !helper.contains("call "),
        "the refresh helper calls:\n{helper}"
    );
    // A module split into codegen units builds the helper from its lines
    // (the native construction path): its `<2 x i64>` return type and the
    // pair it builds must come out as LLVM's own reader makes them.
    let helper = format!("{helper}\n}}\n");
    let ctx = inkwell::context::Context::create();
    let text = crate::inprocess::parse_ir_text(&ctx, &helper, "view_helper_text")
        .unwrap_or_else(|e| panic!("the helper does not parse alone: {e}\n{helper}"));
    let native = crate::inprocess::parse_ir_text(&ctx, "", "view_helper_native")
        .expect("empty module parses");
    crate::dialect::predeclare_function_from_text(&ctx, &native, &helper).expect("predeclare");
    crate::dialect::add_function_from_text(&ctx, &native, &helper)
        .unwrap_or_else(|e| panic!("{e:#}\n{helper}"));
    native.verify().expect("native helper verifies");
    let printed = |m: &inkwell::module::Module<'_>| {
        let all = m.print_to_string().to_string();
        let at = all.find("define ").expect("helper define");
        all[at..].to_string()
    };
    assert!(
        printed(&native).contains("<2 x i64> @perry_ta_view_hold_"),
        "{}",
        printed(&native)
    );
    assert_eq!(printed(&native), printed(&text));
}

#[test]
fn a_written_binding_is_not_held() {
    let write = Stmt::Expr(Expr::LocalSet(1, Box::new(Expr::LocalGet(1))));
    assert!(!held(&scan(
        vec![write],
        &[READ_A, READ_B],
        params(),
        |_| {}
    )));
}

#[test]
fn a_user_call_in_the_loop_refuses_it() {
    let call = Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(11)),
        args: Vec::new(),
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    });
    assert!(!held(&scan(
        vec![call],
        &[READ_A, READ_B],
        params(),
        |_| {}
    )));
}

#[test]
fn a_body_with_try_holds_nothing() {
    let guarded = Stmt::Try {
        body: vec![Stmt::Expr(Expr::Number(1.0))],
        catch: None,
        finally: Some(vec![Stmt::Expr(Expr::Number(2.0))]),
        forof_completion: None,
        byte_offset: 0,
    };
    assert!(!held(&scan(
        vec![guarded],
        &[READ_A, READ_B],
        params(),
        |_| {}
    )));
}

#[test]
fn one_access_per_iteration_is_held() {
    assert!(held(&scan(Vec::new(), &[READ_A], params(), |_| {})));
}

#[test]
fn resumable_bodies_hold_nothing() {
    assert!(!held(&scan(Vec::new(), &[READ_A, READ_B], params(), |f| {
        f.is_async = true;
    })));
    assert!(!held(&scan(Vec::new(), &[READ_A, READ_B], params(), |f| {
        f.is_generator = true;
    })));
}

/// Sloppy mode: `arguments[0] = x` writes `b` through the mapped object.
#[test]
fn a_parameter_mapped_by_sloppy_arguments_is_not_held() {
    let mut ps = params();
    let mut arguments = param(9, "arguments", Type::Any);
    arguments.arguments_object = Some(ArgumentsObjectMeta {
        strict: false,
        simple_parameters: true,
        mapped_parameter_ids: vec![(0, 1), (1, 2)],
        restricted_callee: false,
    });
    ps.push(arguments);
    assert!(!held(&scan(Vec::new(), &[READ_A, READ_B], ps, |f| {
        f.is_strict = false;
    })));
}

/// R-TA-HOLD-LOCAL: `b` is a body local, `var b = src` (a hoisted `Let` of
/// `undefined`, then the declarator's `Let`), with `extra` statements at the
/// start of the loop body.
fn scan_local(extra: Vec<Stmt>, reads: &[u32]) -> Module {
    let ps = vec![
        param(7, "src", Type::Named("Uint8Array".to_string())),
        param(2, "n", Type::Number),
    ];
    scan(extra, reads, ps, |f| {
        let var = |init: Expr| Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "b".to_string(),
            ty: Type::Any,
            mutable: true,
            init: Some(init),
        };
        f.body.insert(0, var(Expr::Undefined));
        f.body.insert(1, var(Expr::LocalGet(7)));
    })
}

#[test]
fn a_local_bound_outside_every_loop_is_held() {
    assert!(held(&scan_local(Vec::new(), &[READ_A, READ_B])));
}

#[test]
fn a_local_written_inside_the_loop_is_not_held() {
    let write = Stmt::Expr(Expr::LocalSet(1, Box::new(Expr::LocalGet(7))));
    assert!(!held(&scan_local(vec![write], &[READ_A, READ_B])));
}

#[test]
fn a_local_declared_inside_the_loop_is_not_held() {
    let redeclare = Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: 1,
        name: "b".to_string(),
        ty: Type::Any,
        mutable: true,
        init: Some(Expr::LocalGet(7)),
    };
    assert!(!held(&scan_local(vec![redeclare], &[READ_A, READ_B])));
}

/// An untyped `b[i] = v` keeps its `PutValueSet` form; a proven one is a
/// site of the hold like a read (one read + one store = two sites).
#[test]
fn a_proven_put_value_store_is_a_site() {
    let store = Stmt::Expr(Expr::PutValueSet {
        target: Box::new(Expr::LocalGet(1)),
        key: Box::new(Expr::LocalGet(4)),
        value: Box::new(Expr::Number(1.0)),
        receiver: Box::new(Expr::LocalGet(1)),
        strict: true,
        element_offset: STORE,
        byte_offset: 0,
        byte_end: 0,
    });
    assert!(held(&scan_local(vec![store], &[READ_A])));
}

/// `b[i]++` with a proven receiver.
fn update() -> Stmt {
    Stmt::Expr(Expr::IndexUpdate {
        object: Box::new(Expr::LocalGet(1)),
        index: Box::new(Expr::LocalGet(4)),
        op: BinaryOp::Add,
        prefix: false,
        strict: true,
        byte_offset: 0,
        byte_end: 0,
        element_offset: STORE,
    })
}

/// `b[i] = b[i] + 1` with a proven receiver.
fn read_modify_write() -> Stmt {
    Stmt::Expr(Expr::IndexSet {
        object: Box::new(Expr::LocalGet(1)),
        index: Box::new(Expr::LocalGet(4)),
        value: Box::new(add(read(READ_B), Expr::Number(1.0))),
        byte_offset: 0,
        byte_end: 0,
        element_offset: STORE,
    })
}

/// The admitted arm after `label`, up to the element store.
fn arm<'a>(f: &'a str, label: &str) -> &'a str {
    let after = f
        .split(&format!("\n{label}"))
        .nth(1)
        .unwrap_or_else(|| panic!("no {label} arm:\n{f}"));
    after.split("store i8").next().expect("the element store")
}

/// A loop whose only sites of `b` are updates holds it: `b[i]++` is a site.
#[test]
fn an_element_update_is_a_site_of_the_hold() {
    assert!(held(&scan(vec![update()], &[], params(), |_| {})));
}

/// A held update loads the held length and base: no storage select and no
/// header load between the bounds test and the element store. The exits of
/// the update are collecting calls, each followed by the refresh (the region
/// proof accepted the function).
#[test]
fn a_held_update_reads_the_held_slots() {
    let ir = ir(&scan(vec![update()], &[READ_A], params(), |_| {}));
    let f = body(&ir, "scan");
    assert!(f.contains("; ta.hold.entry"), "{f}");
    let arm = arm(f, "tael.upd.store");
    assert!(
        !arm.contains("select "),
        "the update selects its storage again:\n{arm}\n{f}"
    );
    assert!(
        f.contains("@js_put_value_set") || f.contains("@js_dyn_index_set"),
        "{f}"
    );
}

/// The same for `b[i] = b[i] + 1`.
#[test]
fn a_held_read_modify_write_reads_the_held_slots() {
    let ir = ir(&scan(
        vec![read_modify_write()],
        &[READ_A],
        params(),
        |_| {},
    ));
    let f = body(&ir, "scan");
    assert!(f.contains("; ta.hold.entry"), "{f}");
    let arm = arm(f, "tael.rmw.load");
    assert!(
        !arm.contains("select "),
        "the store selects its storage again:\n{arm}\n{f}"
    );
}

/// Outside a live region (a user call refuses the loop) the update keeps its
/// header path.
#[test]
fn an_update_outside_a_live_region_keeps_the_header_path() {
    let call = Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(11)),
        args: Vec::new(),
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    });
    let ir = ir(&scan(vec![call, update()], &[READ_A], params(), |_| {}));
    let f = body(&ir, "scan");
    assert!(!f.contains("; ta.hold.entry"), "{f}");
    assert!(arm(f, "tael.upd.store").contains("select "), "{f}");
}

fn effect_call() -> Stmt {
    Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(11)),
        args: Vec::new(),
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    })
}

fn under_if(then_branch: Vec<Stmt>) -> Stmt {
    Stmt::If {
        condition: Expr::Compare {
            op: CompareOp::Lt,
            left: Box::new(Expr::LocalGet(5)),
            right: Box::new(Expr::LocalGet(2)),
            byte_offset: 0,
        },
        then_branch,
        else_branch: None,
    }
}

fn held_with(extra: Vec<Stmt>, reads: &[u32]) -> bool {
    held(&scan(extra, reads, params(), |_| {}))
}

// R-TA-HOLD-COND: three owner sites (27 instructions) pay one refresh (18).
#[test]
fn a_call_in_a_branch_is_held_when_the_sites_pay_its_refresh() {
    let m = scan(
        vec![under_if(vec![effect_call()])],
        &[READ_A, READ_B, READ_A],
        params(),
        |_| {},
    );
    let ir = ir(&m);
    let f = body(&ir, "scan");
    assert!(f.contains("; ta.hold.entry"));
    assert!(f.contains("; ta.hold.refresh"));
}

// Two sites save what one refresh costs: nothing gained, not held.
#[test]
fn a_call_in_a_branch_refuses_the_loop_when_the_sites_do_not_pay() {
    assert!(!held_with(vec![under_if(vec![effect_call()])], &[READ_A]));
    assert!(!held_with(
        vec![under_if(vec![effect_call()])],
        &[READ_A, READ_B]
    ));
}

#[test]
fn every_call_a_trip_can_make_is_paid() {
    let two = || vec![under_if(vec![effect_call()]), under_if(vec![effect_call()])];
    assert!(!held_with(two(), &[READ_A, READ_B, READ_A, READ_B]));
    assert!(held_with(two(), &[READ_A, READ_B, READ_A, READ_B, READ_A]));
    // The arms of one `if` exclude each other: one call per trip.
    let either = Stmt::If {
        condition: Expr::Compare {
            op: CompareOp::Lt,
            left: Box::new(Expr::LocalGet(5)),
            right: Box::new(Expr::LocalGet(2)),
            byte_offset: 0,
        },
        then_branch: vec![effect_call()],
        else_branch: Some(vec![effect_call()]),
    };
    assert!(held_with(vec![either], &[READ_A, READ_B, READ_A]));
}

#[test]
fn a_call_in_a_loop_of_the_trip_refuses_the_loop() {
    let inner = Stmt::While {
        condition: Expr::Compare {
            op: CompareOp::Lt,
            left: Box::new(Expr::LocalGet(5)),
            right: Box::new(Expr::LocalGet(2)),
            byte_offset: 0,
        },
        body: vec![effect_call()],
    };
    assert!(!held_with(
        vec![under_if(vec![inner])],
        &[READ_A, READ_B, READ_A, READ_B, READ_A]
    ));
}

#[test]
fn a_call_in_the_test_of_an_if_runs_on_every_trip() {
    let Stmt::Expr(call) = effect_call() else {
        unreachable!()
    };
    let tested = Stmt::If {
        condition: call,
        then_branch: Vec::new(),
        else_branch: None,
    };
    assert!(!held_with(
        vec![tested],
        &[READ_A, READ_B, READ_A, READ_B, READ_A]
    ));
}
