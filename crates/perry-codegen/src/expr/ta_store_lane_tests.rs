//! R-TA-STORE-LANE: a discarded element store into a facts-proven owner of an
//! integer kind whose value is an i32 chain stores the element from the lane:
//! no Number test, no double round trip. A consumed store, a float kind, and
//! Uint8Clamped with a chain not bounded below 2^31 keep the Number store.
use super::*;

fn v() -> Box<Expr> {
    Box::new(Expr::LocalGet(3))
}

fn int(n: i64) -> Box<Expr> {
    Box::new(Expr::Integer(n))
}

fn bin(op: BinaryOp, l: Box<Expr>, r: Box<Expr>) -> Box<Expr> {
    Box::new(Expr::Binary {
        op,
        left: l,
        right: r,
        byte_offset: 0,
    })
}

/// `put(a, i, v) { a[3] = value }` (discarded) and `keep(a, i, v) { return
/// (a[3] = value) }` (consumed), `a` proven an owner of `kind`.
fn lane_ir(kind: u8, value: Box<Expr>) -> String {
    lane_ir_key(kind, value, Expr::Integer(3))
}

/// [`lane_ir`] with the store's key.
fn lane_ir_key(kind: u8, value: Box<Expr>, key: Expr) -> String {
    lane_ir_for(None, kind, value, key)
}

/// [`lane_ir_key`] for `target` (`None`: the host).
fn lane_ir_for(target: Option<&str>, kind: u8, value: Box<Expr>, key: Expr) -> String {
    let mut m = Module::new("typed_element_store_lane.js");
    let set = |value: Box<Expr>| Expr::IndexSet {
        object: Box::new(Expr::LocalGet(1)),
        index: Box::new(key.clone()),
        value,
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
    };
    let params = || {
        vec![
            param(1, "a", Type::Any),
            param(2, "i", Type::Any),
            param(3, "v", Type::Any),
        ]
    };
    m.functions = vec![
        function(10, "put", params(), vec![Stmt::Expr(set(value.clone()))]),
        function(
            11,
            "keep",
            params(),
            vec![Stmt::Return(Some(set(value)), 0)],
        ),
    ];
    m.init_kind = ModuleInitKind::Eager;
    let mut facts = crate::codegen::ElisionFacts::default();
    facts.indexed_owners.insert(
        1,
        crate::codegen::FactsIndexedOwner {
            kind,
            min_len: 0,
            exact_len: None,
            fixed_len: None,
            entry_born: true,
            allocations: vec!["birth:a".into()],
            named: false,
        },
    );
    let mut opts = super::super::class_field_barrier_tests::ir_opts();
    opts.target = target.map(str::to_string);
    opts.program_facts = crate::codegen::ProgramFactsView {
        elision: std::sync::Arc::new(facts),
        ..Default::default()
    };
    String::from_utf8(compile_module(&m, opts).expect("module compiles")).unwrap()
}

/// The Number store\x27s admission: the in-block conversion of an integer kind, or the
/// plain-Number test plus round-half-even of Uint8Clamped / the float kinds.
fn number_store(f: &str) -> bool {
    // R-TA-STORE-NUMBER: a proven Number converts with the inline exact
    // ToInt32 (`toint32_wrap`) inside the store block. A chain's own ToInt32
    // (`v | 0`) is lowered before the store.
    // The integer kinds' admitted Number converts in the store block itself
    // (`fptosi double`, or `fjcvtzs`, which is ToInt32 in one instruction, on
    // arm64 macOS); a lane store there only narrows its i32.
    // R-EXACT-SUM: a Number that is an exact i64 sum converts there by its
    // low bits (`trunc i64`); the assignment's value is `sitofp` of the i64.
    f.split("\ntael.set.store").skip(1).any(|b| {
        b.split("\n\n").next().is_some_and(|blk| {
            blk.contains("fptosi double")
                || blk.contains("@llvm.aarch64.fjcvtzs(double")
                || blk
                    .lines()
                    .any(|l| l.contains("trunc i64") && l.ends_with("to i32"))
        })
    }) || f
        .find("tael.set.store")
        .is_some_and(|at| f[at..].contains("toint32.exact"))
        || f.contains("llvm.roundeven")
        || f.contains("fptrunc")
        || f.contains("store double")
}

/// `(v | 0) + (v | 0)`: an i32 chain (its i32 lowering is ToInt32 of the sum)
/// whose value may pass int32, so it is no exact int32 (R-TA-INT-LANE does
/// not take it) and only R-TA-STORE-LANE's discarded store takes its lane.
fn chain() -> Box<Expr> {
    let toint = || bin(BinaryOp::BitOr, v(), int(0));
    bin(BinaryOp::Add, toint(), toint())
}

/// The runtime exit of the store (`tael.set.slow`), when it makes the call.
fn exit(f: &str) -> Option<&str> {
    let at = f.find("\ntael.set.slow")?;
    let blk = f[at + 1..].split("\n\n").next()?;
    blk.contains("call double @js_dyn_index_set_strict(")
        .then_some(blk)
}

#[test]
fn a_discarded_int_chain_store_takes_the_lane() {
    for (name, kind) in KINDS {
        let ir = lane_ir(kind, chain());
        let (put, keep) = (body(&ir, "put"), body(&ir, "keep"));
        if kind >= 9 {
            continue;
        }
        assert!(
            put.contains("tael.set.store"),
            "{name}: no inline store:\n{put}"
        );
        assert!(
            keep.contains("tael.set.store"),
            "{name}: no inline store (consumed)"
        );
        assert!(
            number_store(keep),
            "{name}: a consumed store keeps the Number store:\n{keep}"
        );
        // Uint8Clamped: the chain is not bounded below 2^31.
        let lane = matches!(kind, 0..=5);
        assert_eq!(
            !number_store(put),
            lane,
            "{name}: lane store expected={lane}:\n{put}"
        );
        // R-TA-OOB-QUIET: the chain is a Number, so past the end of the proven
        // owner it is stored nowhere, inline, for every kind with an inline arm.
        assert!(
            !put.contains("call double @js_dyn_index_set_strict("),
            "{name}: a Number past the end of a proven owner needs no exit:\n{put}"
        );
    }
}

/// An element read as the key is `undefined` past its end: the property
/// "undefined" gets the value itself. The exit evaluates a value of element
/// reads again for that, so it keeps the lane; any other value takes the
/// Number store.
#[test]
fn a_key_that_can_miss_stores_the_value_itself_at_its_exit() {
    let read = |index: i64| {
        Box::new(Expr::IndexGet {
            object: Box::new(Expr::LocalGet(1)),
            index: int(index),
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })
    };
    // The store block itself converts a Number; a lane's i32 is only narrowed.
    let converts = |f: &str| {
        let at = f.split("\ntael.set.store").nth(1).expect("an inline store");
        let block = at.split("\n\n").next().unwrap();
        let sum = |l: &str| l.contains("trunc i64") && l.ends_with("to i32");
        block.contains("fptosi double")
            || block.contains("fjcvtzs(double")
            || block.lines().any(sum)
    };
    for (name, kind) in KINDS.into_iter().filter(|(_, kind)| *kind <= 5) {
        // The sum of an element of at most 16 bits is an exact int32.
        if kind < 4 {
            let ir = lane_ir_key(kind, bin(BinaryOp::Add, read(1), int(1)), *read(9));
            let put = body(&ir, "put");
            assert!(!converts(put), "{name}: the lane is not taken:\n{put}");
            assert!(exit(put).is_some(), "{name}: no exit:\n{put}");
        }
        let put = &lane_ir_key(kind, chain(), *read(9));
        assert!(converts(body(put, "put")), "{name}: a lane:\n{put}");
    }
}

/// R-TA-INT-LANE: `v | 0` is an exact int32, so kinds 0-5 store its low bits
/// whether or not the assignment's value is used: the element is a `trunc`
/// of the int (or the int), and the assignment's value is `sitofp` of it.
/// Uint8Clamped and the float kinds keep the Number store.
#[test]
fn an_exact_int32_store_takes_the_int_lane_consumed_or_not() {
    let toint = bin(BinaryOp::BitOr, v(), int(0));
    for (name, kind) in KINDS {
        if kind >= 9 {
            continue;
        }
        let ir = lane_ir(kind, toint.clone());
        let int_lane = matches!(kind, 0..=5);
        for f in ["put", "keep"] {
            let b = body(&ir, f);
            assert!(b.contains("tael.set.store"), "{name} {f}: no inline store");
            // Uint8Clamped `put`: the chain is not bounded below 2^31.
            assert_eq!(
                !number_store(b),
                int_lane,
                "{name} {f}: int lane expected={int_lane}:\n{b}"
            );
            assert!(
                !b.contains("call double @js_dyn_index_set_strict("),
                "{name} {f}: a Number past the end of a proven owner needs no exit:\n{b}"
            );
        }
        if int_lane {
            let keep = body(&ir, "keep");
            let done = keep.split("\ntael.set.done").nth(1).unwrap_or("");
            assert!(
                done.contains("sitofp i32"),
                "{name}: the assignment's value is the int's Number:\n{keep}"
            );
        }
    }
}

#[test]
fn uint8_clamped_takes_the_lane_only_below_2_pow_31() {
    // `((v | 0) & 255) - 300`: |value| < 2^9, the lane is the value: clamp it.
    let toint = bin(BinaryOp::BitOr, v(), int(0));
    let small = bin(
        BinaryOp::Sub,
        bin(BinaryOp::BitAnd, toint, int(255)),
        int(300),
    );
    let ir = lane_ir(8, small);
    let put = body(&ir, "put");
    assert!(!number_store(put), "bounded chain takes the lane:\n{put}");
    assert!(
        put.contains("icmp sgt i64") && put.contains("icmp slt i64"),
        "the lane is clamped:\n{put}"
    );
    // `v | 0` is a full int32 range lane: ToUint8Clamp of it is not modular,
    // but the lane is the value: still not admitted (bits 32 > 31).
    let ir = lane_ir(8, bin(BinaryOp::BitOr, v(), int(0)));
    assert!(
        number_store(body(&ir, "put")),
        "an unbounded chain keeps the Number store"
    );
}

#[test]
fn a_value_that_is_no_int_chain_keeps_the_number_store() {
    for target in crate::testing::NATIVE_TARGETS {
        let half = bin(BinaryOp::Mul, v(), Box::new(Expr::Number(0.5)));
        for value in [half, v()] {
            let ir = lane_ir_for(Some(target), 1, value, Expr::Integer(3));
            let put = body(&ir, "put");
            assert!(number_store(put), "{target}:\n{put}");
        }
    }
}

#[test]
fn a_key_that_may_be_a_string_keeps_the_number_store() {
    // `a[i] = (v | 0) + (v | 0)` with an untyped `i`: at run time `i` may be
    // "foo", whose exit stores an ordinary property that must get the value
    // itself, not ToInt32 of it.
    let ir = lane_ir_key(1, chain(), Expr::LocalGet(2));
    let put = body(&ir, "put");
    assert!(
        number_store(put),
        "an unproven key keeps the Number store:\n{put}"
    );
    assert!(
        exit(put).is_some(),
        "an unproven key keeps its exit:\n{put}"
    );
}

/// R-TA-INT-LANE with a key that may be a string: an exact int32 IS the
/// value, so the element takes the int, and the exit (kept: the key is no
/// proven integer index, so R-TA-OOB-QUIET does not apply) gets the int's
/// Number, made in the exit block.
#[test]
fn an_exact_int32_under_a_key_that_may_be_a_string_keeps_the_exit() {
    let ir = lane_ir_key(1, bin(BinaryOp::BitOr, v(), int(0)), Expr::LocalGet(2));
    for f in ["put", "keep"] {
        let b = body(&ir, f);
        assert!(!number_store(b), "{f}: the int lane:\n{b}");
        let exit = exit(b).unwrap_or_else(|| panic!("{f}: an unproven key keeps its exit:\n{b}"));
        assert!(
            exit.contains("sitofp i32"),
            "{f}: the exit gets the int's Number:\n{b}"
        );
    }
}
