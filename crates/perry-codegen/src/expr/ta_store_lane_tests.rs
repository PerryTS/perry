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
            allocations: vec!["birth:a".into()],
        },
    );
    let mut opts = super::super::class_field_barrier_tests::ir_opts();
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
    // (`fptosi double`); a lane store there only narrows its i32.
    f.split("\ntael.set.store").skip(1).any(|b| {
        b.split("\n\n")
            .next()
            .is_some_and(|blk| blk.contains("fptosi double"))
    }) || f
        .find("tael.set.store")
        .is_some_and(|at| f[at..].contains("toint32.exact"))
        || f.contains("llvm.roundeven")
        || f.contains("fptrunc")
        || f.contains("store double")
}

#[test]
fn a_discarded_int_chain_store_takes_the_lane() {
    let toint = bin(BinaryOp::BitOr, v(), int(0));
    for (name, kind) in KINDS {
        let ir = lane_ir(kind, toint.clone());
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
        let lane = matches!(kind, 0..=5);
        assert_eq!(
            !number_store(put),
            lane,
            "{name}: lane store expected={lane}:\n{put}"
        );
        // R-TA-OOB-QUIET: `v | 0` is a Number, so past the end of the proven
        // owner it is stored nowhere, inline, for every kind with an inline arm.
        assert!(
            !put.contains("call double @js_dyn_index_set_strict("),
            "{name}: a Number past the end of a proven owner needs no exit:\n{put}"
        );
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
    let ir = lane_ir(1, bin(BinaryOp::Mul, v(), Box::new(Expr::Number(0.5))));
    assert!(number_store(body(&ir, "put")));
    let ir = lane_ir(1, v());
    assert!(number_store(body(&ir, "put")));
}

#[test]
fn a_key_that_may_be_a_string_keeps_the_number_store() {
    // `a[i] = v | 0` with an untyped `i`: at run time `i` may be "foo", whose
    // exit stores an ordinary property that must get the value itself.
    let ir = lane_ir_key(1, bin(BinaryOp::BitOr, v(), int(0)), Expr::LocalGet(2));
    assert!(
        number_store(body(&ir, "put")),
        "an unproven key keeps the Number store"
    );
}
