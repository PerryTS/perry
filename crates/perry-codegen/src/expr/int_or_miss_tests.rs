//! R-INT-OR-MISS (`expr::int_or_miss`), checked on the emitted IR of small
//! functions over `a: Int16Array` and `b: Uint8Array` with every read
//! proven (R-TA-SITE). The keys are literals or the counter: a key must be
//! a Number wherever it is evaluated.
use super::{body, function, param};
use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::compile_module;
use perry_hir::types::Type;
use perry_hir::{BinaryOp, CompareOp, Expr, LogicalOp, Module, ModuleInitKind, Stmt, UpdateOp};

const A: u32 = 1;
const B: u32 = 2;
const I: u32 = 3;
const J: u32 = 4;
const SITES: [u32; 4] = [31, 33, 35, 37];

fn binary(op: BinaryOp, left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        op,
        left: Box::new(left),
        right: Box::new(right),
        byte_offset: 0,
    }
}

fn compare(op: CompareOp, left: Expr, right: Expr) -> Expr {
    Expr::Compare {
        op,
        left: Box::new(left),
        right: Box::new(right),
        byte_offset: 0,
    }
}

fn read(site: usize, object: u32, index: Expr) -> Expr {
    Expr::IndexGet {
        element_offset: SITES[site],
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(object)),
        index: Box::new(index),
    }
}

fn declare(id: u32, name: &str, lexical: bool, init: Expr) -> Stmt {
    Stmt::Let {
        lexical,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Any,
        mutable: true,
        init: Some(init),
    }
}

/// The IR of `f(a: Int16Array, b: Uint8Array, i: number, j: number)`.
fn compile(stmts: Vec<Stmt>) -> String {
    compile_with(stmts, &[])
}

/// [`compile`] with R-TA-KEY-MISS published for the sites `key_miss`.
fn compile_with(stmts: Vec<Stmt>, key_miss: &[usize]) -> String {
    compile_facts(stmts, key_miss, &[])
}

/// [`compile_with`], the facts proving each of `numbers` a Number.
fn compile_facts(stmts: Vec<Stmt>, key_miss: &[usize], numbers: &[u32]) -> String {
    let f = function(
        10,
        "f",
        vec![
            param(A, "a", Type::Named("Int16Array".to_string())),
            param(B, "b", Type::Named("Uint8Array".to_string())),
            param(I, "i", Type::Number),
            param(J, "j", Type::Number),
        ],
        stmts,
    );
    let mut m = Module::new("int_or_miss.ts");
    m.functions = vec![f];
    m.init_kind = ModuleInitKind::Eager;
    let mut elision = ElisionFacts::default();
    // Sites 0 and 2 read `a` (Int16, kind 2), sites 1 and 3 read `b` (Uint8, kind 1).
    for (n, site) in SITES.iter().enumerate() {
        elision
            .ta_elements
            .insert(*site, if n % 2 == 0 { 2 } else { 1 });
    }
    for &n in key_miss {
        elision.ta_key_miss.insert(SITES[n]);
    }
    elision.number_inputs.extend(numbers.iter().copied());
    let mut opts = crate::expr::class_field_barrier_tests::ir_opts();
    opts.program_facts = ProgramFactsView {
        elision: std::sync::Arc::new(elision),
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&m, opts).expect("module compiles"))
        .expect("LLVM IR should be UTF-8");
    body(&ir, "f").to_string()
}

fn count(f: &str, needle: &str) -> usize {
    f.lines().filter(|l| l.contains(needle)).count()
}

fn labels(f: &str, prefix: &str) -> usize {
    f.lines()
        .filter(|l| l.starts_with(prefix) && l.ends_with(':'))
        .count()
}

/// `const x = a[i]; const y = b[j]; return x < y`: each read is one pair,
/// sign-extended for Int16 and zero-extended for Uint8, and the compare is
/// one signed integer compare masked by the two bits.
#[test]
fn a_compare_of_two_read_locals_is_one_integer_compare() {
    let f = compile(vec![
        declare(5, "x", true, read(0, A, Expr::Integer(0))),
        declare(6, "y", true, read(1, B, Expr::Integer(1))),
        Stmt::Return(
            Some(compare(CompareOp::Lt, Expr::LocalGet(5), Expr::LocalGet(6))),
            0,
        ),
    ]);
    assert_eq!(labels(&f, "tael.iom.slow"), 2, "one pair per read:\n{f}");
    assert!(f.contains("sext i16"), "Int16 is sign-extended:\n{f}");
    assert!(f.contains("zext i8"), "Uint8 is zero-extended:\n{f}");
    assert_eq!(count(&f, "icmp slt i64"), 1, "{f}");
    assert_eq!(count(&f, "@js_rel_"), 0, "{f}");
}

fn mixed(result: Expr) -> Vec<Stmt> {
    vec![
        declare(5, "w", true, read(0, A, Expr::Integer(0))),
        Stmt::If {
            condition: compare(CompareOp::Gt, Expr::LocalGet(J), Expr::Number(2.0)),
            then_branch: vec![Stmt::Expr(Expr::LocalSet(
                5,
                Box::new(binary(
                    BinaryOp::Add,
                    read(2, A, Expr::Integer(1)),
                    Expr::Number(1.0),
                )),
            ))],
            else_branch: None,
        },
        Stmt::Return(Some(result), 0),
    ]
}

/// A local written as a raw read (`undefined` on a miss) and as a sum (NaN
/// on a miss) has one bit for two values: it is a pair only where no reader
/// needs to tell them apart.
#[test]
fn a_local_of_both_miss_kinds_is_refused_where_it_is_read_as_a_value() {
    let as_value = compile(mixed(Expr::LocalGet(5)));
    // The one pair is the read in `a[1] + 1` (R-ADD-NUMBER), not the local's.
    assert_eq!(labels(&as_value, "tael.iom.slow"), 1, "{as_value}");
    let compared = compile(mixed(compare(
        CompareOp::Lt,
        Expr::LocalGet(5),
        Expr::Number(5.0),
    )));
    assert!(labels(&compared, "tael.iom.slow") > 0, "{compared}");
    assert_eq!(count(&compared, "icmp slt i64"), 1, "{compared}");
}

fn counter_loop(head_lexical_elsewhere: bool) -> Vec<Stmt> {
    let mut stmts = vec![declare(7, "sum", true, Expr::Number(0.0))];
    if head_lexical_elsewhere {
        // A mention of the head binding outside its `for` (a `var`).
        stmts.push(Stmt::Expr(Expr::LocalGet(5)));
    }
    stmts.push(Stmt::For {
        init: Some(Box::new(declare(
            5,
            "m",
            false,
            read(0, A, Expr::Integer(0)),
        ))),
        condition: Some(compare(
            CompareOp::Lt,
            Expr::LocalGet(5),
            read(1, B, Expr::Integer(1)),
        )),
        update: Some(Expr::Update {
            id: 5,
            op: UpdateOp::Increment,
            prefix: false,
        }),
        body: vec![Stmt::Expr(Expr::LocalSet(
            7,
            Box::new(binary(
                BinaryOp::BitOr,
                Expr::LocalGet(7),
                read(3, B, Expr::LocalGet(5)),
            )),
        ))],
    });
    stmts.push(Stmt::Return(Some(Expr::LocalGet(7)), 0));
    stmts
}

/// `for (let m = a[i]; m < b[j]; m++) sum |= b[m]`: the counter is a pair;
/// its bit is read by the exit compare only. In the body and the update the
/// compare was true, so `m` is an exact integer there: the key of `b[m]` and
/// the increment load no bit.
#[test]
fn a_bounded_counter_has_its_bit_clear_in_the_body_and_the_update() {
    let f = compile(counter_loop(false));
    // The exit compare; the key of `b[m]` has its own sign test.
    assert!(count(&f, "icmp slt i64") >= 1, "{f}");
    assert_eq!(
        count(&f, "load i1,"),
        1,
        "only the exit compare reads the bit:\n{f}"
    );
    assert!(labels(&f, "tael.iom.slow") >= 2, "{f}");
}

/// A `for` head binding with a mention outside the statement (a `var`) can
/// be read ahead of its declaration, before the pair was ever written.
#[test]
fn a_for_head_binding_named_outside_its_loop_is_refused() {
    let f = compile(counter_loop(true));
    assert_eq!(count(&f, "load i1,"), 0, "{f}");
    assert_eq!(labels(&f, "tael.iom."), 0, "{f}");
}

fn store(site: usize, object: u32, index: i64, value: Expr) -> Stmt {
    Stmt::Expr(Expr::IndexSet {
        object: Box::new(Expr::LocalGet(object)),
        index: Box::new(Expr::Integer(index)),
        value: Box::new(value),
        byte_offset: 0,
        byte_end: 0,
        element_offset: SITES[site],
    })
}

fn a_plus_b() -> Expr {
    binary(
        BinaryOp::Add,
        read(0, A, Expr::Integer(0)),
        read(1, B, Expr::Integer(1)),
    )
}

fn or_zero(e: Expr) -> Stmt {
    Stmt::Return(Some(binary(BinaryOp::BitOr, e, Expr::Integer(0))), 0)
}

/// `(a[0] + b[1]) | 0`: one `i64` add, the two bits ORed and folded once
/// over the whole sum, and no Number in between.
#[test]
fn toint32_of_a_sum_of_reads_is_an_integer_add() {
    let f = compile(vec![or_zero(a_plus_b())]);
    assert_eq!(labels(&f, "tael.iom.slow"), 2, "{f}");
    let sum = f
        .lines()
        .find_map(|l| l.split_once(" = trunc i64 ")?.1.strip_suffix(" to i32"))
        .expect("the sum is truncated");
    assert_eq!(count(&f, &format!("{sum} = add i64 ")), 1, "{f}");
    assert_eq!(count(&f, " fadd "), 0, "{f}");
    assert_eq!(count(&f, "toint32."), 0, "{f}");
    assert_eq!(count(&f, " or i1 "), 1, "one bit for the whole sum:\n{f}");
    assert_eq!(count(&f, ", i32 0, i32 "), 1, "one fold:\n{f}");
}

/// The same sum stored into an integer element.
#[test]
fn a_sum_of_reads_stored_into_an_integer_element_is_an_integer_add() {
    let sum = binary(
        BinaryOp::Sub,
        a_plus_b(),
        binary(
            BinaryOp::Mul,
            read(0, A, Expr::Integer(2)),
            Expr::Integer(1 << 20),
        ),
    );
    let f = compile(vec![store(2, A, 3, sum)]);
    assert_eq!(count(&f, " fadd "), 0, "{f}");
    assert_eq!(count(&f, " fsub "), 0, "{f}");
    assert_eq!(count(&f, "llvm.fabs.f64"), 0, "{f}");
    assert_eq!(labels(&f, "tael.iom.slow"), 3, "{f}");
}

/// Past 2^53 the Number sum is rounded, and an operand that may be a string
/// or a BigInt runs ToNumeric: neither is an integer add.
#[test]
fn a_wide_sum_and_an_unproven_operand_keep_their_lowering() {
    let mut wide = read(0, A, Expr::Integer(0));
    for _ in 0..2 {
        wide = binary(BinaryOp::Mul, wide, Expr::Integer(1 << 20));
    }
    let f = compile(vec![or_zero(binary(
        BinaryOp::Add,
        wide,
        read(1, B, Expr::Integer(1)),
    ))]);
    assert_eq!(count(&f, "mul i64"), 0, "{f}");
    assert_eq!(count(&f, " fmul "), 2, "{f}");
    assert_eq!(count(&f, " fadd "), 1, "{f}");
    let f = compile(vec![or_zero(binary(
        BinaryOp::Add,
        read(0, A, Expr::Integer(0)),
        Expr::String("5".to_string()),
    ))]);
    assert_eq!(labels(&f, "tael.iom.slow"), 0, "{f}");
}

/// `const c = b[0]; "5" << c`: a string is no node, but `<<` over the pair
/// local `c` is an int32 whatever the other operand is. This module cannot
/// compute it, so it leaves it to the operator's own lowering, as the root
/// of a value and as an operand of a sum: taking the root and asking that
/// lowering for it would never end. The same for `i[c] | 0` over a receiver
/// of no proven kind, whose pair local stands in the key only.
#[test]
fn a_bitwise_node_over_an_operand_that_is_none_keeps_its_own_lowering() {
    let shl = || {
        binary(
            BinaryOp::Shl,
            Expr::String("5".to_string()),
            Expr::LocalGet(5),
        )
    };
    let with = |result: Expr| {
        compile(vec![
            declare(5, "c", true, read(1, B, Expr::Integer(0))),
            // A key is no lane position (R-U8-ARITH), so `c` takes a pair.
            Stmt::Expr(read(0, A, Expr::LocalGet(5))),
            Stmt::Return(Some(result), 0),
        ])
    };
    let root = with(shl());
    assert!(labels(&root, "tael.iom.slow") >= 1, "{root}");
    let sum = with(binary(
        BinaryOp::BitOr,
        binary(BinaryOp::Add, shl(), read(3, B, Expr::Integer(1))),
        Expr::Integer(0),
    ));
    assert!(labels(&sum, "tael.iom.slow") >= 2, "{sum}");
    assert_eq!(count(&sum, " fadd "), 0, "{sum}");
    let unproven = Expr::IndexGet {
        element_offset: 99,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(I)),
        index: Box::new(Expr::LocalGet(5)),
    };
    let or0 = binary(BinaryOp::BitOr, unproven, Expr::Integer(0));
    let keyed = with(or0.clone());
    assert!(labels(&keyed, "tael.iom.slow") >= 1, "{keyed}");
    // `(i[c] | 0) || 12` has no leaf of this module and is no R-EXACT-SUM
    // form: a selection over its operands.
    let or12 = Expr::Logical {
        op: LogicalOp::Or,
        left: Box::new(or0),
        right: Box::new(Expr::Integer(12)),
        byte_offset: 0,
    };
    let selected = with(binary(BinaryOp::Add, or12, Expr::LocalGet(5)));
    assert!(labels(&selected, "tael.iom.slow") >= 1, "{selected}");
}

/// `(a[b[1]] + 1) | 0`: the key `b[1]` may be `undefined`.
fn keyed_by_a_read() -> Vec<Stmt> {
    vec![or_zero(binary(
        BinaryOp::Add,
        read(0, A, read(1, B, Expr::Integer(1))),
        Expr::Integer(1),
    ))]
}

/// R-TA-KEY-MISS: with the fact the key is a pair, a missed key is -1, and
/// the read's bounds test is one unsigned compare of that full-width value;
/// no block is added beside the two reads' own.
#[test]
fn a_key_that_may_be_undefined_is_a_pair_with_the_fact() {
    let f = compile_with(keyed_by_a_read(), &[0]);
    assert_eq!(labels(&f, "tael.iom.slow"), 2, "{f}");
    let key = f
        .lines()
        .find_map(|l| {
            let (name, rest) = l.trim().split_once(" = select i1 ")?;
            rest.contains(", i64 -1, i64 ").then_some(name)
        })
        .unwrap_or_else(|| panic!("the missed key is -1:\n{f}"));
    assert_eq!(count(&f, ", i64 -1, i64 "), 1, "{f}");
    assert_eq!(
        count(&f, &format!("icmp ult i64 {key},")),
        1,
        "the bounds test compares the selected key itself:\n{f}"
    );
    // Nothing narrows or converts the key ahead of its test.
    for l in f
        .lines()
        .take_while(|l| !l.contains(&format!("icmp ult i64 {key},")))
    {
        assert!(
            !l.contains(&format!("{key} to ")) && !l.contains(&format!("@llvm.assume(i1 {key}")),
            "{l}\n{f}"
        );
    }
    assert_eq!(count(&f, " fadd "), 0, "{f}");
}

/// Without the fact the key `undefined` may name a property: the read is no
/// node and nothing of the pair key is emitted.
#[test]
fn a_key_that_may_be_undefined_is_no_pair_without_the_fact() {
    let f = compile(keyed_by_a_read());
    assert_eq!(count(&f, ", i64 -1, i64 "), 0, "{f}");
    // The fact of another site does not carry over.
    let f = compile_with(keyed_by_a_read(), &[2]);
    assert_eq!(count(&f, ", i64 -1, i64 "), 0, "{f}");
}

/// `return (a[b[1]] || 12) + b[2]`, with no local of this module: the tree
/// is lowered for the pair key alone, and only its result is a Number.
#[test]
fn a_value_over_a_pair_key_read_needs_no_local() {
    let stmts = || {
        vec![Stmt::Return(
            Some(binary(
                BinaryOp::Add,
                Expr::Logical {
                    op: LogicalOp::Or,
                    left: Box::new(read(0, A, read(1, B, Expr::Integer(1)))),
                    right: Box::new(Expr::Integer(12)),
                    byte_offset: 0,
                },
                read(3, B, Expr::Integer(2)),
            )),
            0,
        )]
    };
    let f = compile_with(stmts(), &[0]);
    assert_eq!(count(&f, ", i64 -1, i64 "), 1, "{f}");
    assert_eq!(count(&f, " fadd "), 0, "{f}");
    // The result alone: a key that names no element is answered without the
    // `[[Get]]` (R-TA-KEY-EXACT), so neither it nor its key is made a Number.
    assert_eq!(count(&f, " sitofp i64 "), 1, "{f}");
    assert_eq!(count(&f, "@js_dyn_index_get("), 0, "{f}");
    let f = compile(stmts());
    assert_eq!(count(&f, ", i64 -1, i64 "), 0, "{f}");
}

/// The fact does not rule out a BigInt key: a key whose own site has no
/// proven integer kind (a BigInt kind is never published) is no pair.
#[test]
fn a_key_of_no_proven_integer_kind_is_no_pair_with_the_fact() {
    let key = Expr::IndexGet {
        element_offset: 39,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(B)),
        index: Box::new(Expr::Integer(1)),
    };
    let f = compile_with(
        vec![or_zero(binary(
            BinaryOp::Add,
            read(0, A, key),
            Expr::Integer(1),
        ))],
        &[0],
    );
    assert_eq!(count(&f, ", i64 -1, i64 "), 0, "{f}");
}

/// A key that is a Number here keeps its lowering with the fact present.
#[test]
fn a_number_key_ignores_the_key_miss_fact() {
    let with = compile_with(vec![or_zero(a_plus_b())], &[0, 1]);
    let without = compile(vec![or_zero(a_plus_b())]);
    assert_eq!(with, without);
}

const DYNAMIC_ADD: &str = "call double @js_dynamic_string_or_number_add";

/// `const x = b[0]; return <result>` with `i` a proven Number or not.
fn add_to_read(result: Expr, i_is_number: bool) -> String {
    let numbers: &[u32] = if i_is_number { &[I] } else { &[] };
    compile_facts(
        vec![
            declare(5, "x", true, read(1, B, Expr::Integer(0))),
            Stmt::Return(Some(result), 0),
        ],
        &[],
        numbers,
    )
}

/// R-ADD-NUMBER: a Number plus a local with a pair, on either side, is one
/// `fadd` of the integer's double, NaN where the bit is set.
#[test]
fn a_number_plus_a_read_local_is_one_float_add() {
    for (l, r) in [(I, 5), (5, I)] {
        let f = add_to_read(
            binary(BinaryOp::Add, Expr::LocalGet(l), Expr::LocalGet(r)),
            true,
        );
        assert_eq!(count(&f, DYNAMIC_ADD), 0, "{f}");
        assert_eq!(labels(&f, "guarded_add."), 0, "{f}");
        assert_eq!(count(&f, "fadd double"), 1, "{f}");
        assert_eq!(count(&f, "double 0x7FF8000000000000, double"), 1, "{f}");
    }
}

/// The same for the read in place, and for a tree of pairs beside the Number:
/// the tree is summed as integers and converts once.
#[test]
fn a_number_plus_a_read_or_a_tree_of_pairs_is_one_float_add() {
    let direct = add_to_read(
        binary(
            BinaryOp::Add,
            Expr::LocalGet(I),
            read(3, B, Expr::Integer(2)),
        ),
        true,
    );
    let tree = add_to_read(
        binary(
            BinaryOp::Add,
            Expr::LocalGet(I),
            binary(
                BinaryOp::Add,
                binary(BinaryOp::Mul, Expr::LocalGet(5), Expr::Integer(3)),
                Expr::LocalGet(5),
            ),
        ),
        true,
    );
    for f in [&direct, &tree] {
        assert_eq!(count(f, DYNAMIC_ADD), 0, "{f}");
        assert_eq!(count(f, "fadd double"), 1, "{f}");
    }
    assert!(count(&tree, "mul i64") >= 1, "{tree}");
}

/// The other operand may be a string: `+` keeps its dynamic arm.
#[test]
fn an_unproven_operand_keeps_the_dynamic_add() {
    let f = add_to_read(
        binary(BinaryOp::Add, Expr::LocalGet(I), Expr::LocalGet(5)),
        false,
    );
    assert!(count(&f, DYNAMIC_ADD) >= 1, "{f}");
}

/// An element read at a site with no proof may hold anything.
#[test]
fn a_read_of_an_unproven_site_keeps_the_dynamic_add() {
    let unproven = Expr::IndexGet {
        element_offset: 41,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(J)),
        index: Box::new(Expr::Integer(0)),
    };
    let f = add_to_read(binary(BinaryOp::Add, Expr::LocalGet(I), unproven), true);
    assert!(count(&f, "js_dynamic_string_or_number_add") >= 1, "{f}");
}
