use super::*;
use crate::collectors::int_valued_ta_locals::IntTaInputs;
use perry_hir::{BinaryOp, Expr, Param, Stmt, UpdateOp};

fn let_stmt(id: u32, ty: HirType, init: Option<Expr>) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: format!("v{id}"),
        ty,
        mutable: true,
        init,
    }
}

fn set(id: u32, rhs: Expr) -> Stmt {
    Stmt::Expr(Expr::LocalSet(id, Box::new(rhs)))
}

fn bin(op: BinaryOp, l: Expr, r: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op,
        left: Box::new(l),
        right: Box::new(r),
    }
}

fn xor(l: Expr, r: Expr) -> Expr {
    bin(BinaryOp::BitXor, l, r)
}

/// `S[idx]` — an element read on local `arr_id`.
fn idx_get(arr_id: u32, idx: Expr) -> Expr {
    Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(arr_id)),
        index: Box::new(idx),
    }
}

fn u8_get(arr_id: u32, idx: Expr) -> Expr {
    Expr::Uint8ArrayGet {
        element_offset: 0,
        array: Box::new(Expr::LocalGet(arr_id)),
        index: Box::new(idx),
    }
}

/// Params: `arr: Int32Array` (id 0), `off: number` (id 1) unless overridden.
fn int32_array_param(id: u32) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: format!("p{id}"),
        ty: HirType::Named("Int32Array".to_string()),
        default: None,
        decorators: vec![],
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

fn typed_param(id: u32, class: &str) -> Param {
    Param {
        ty: HirType::Named(class.to_string()),
        ..int32_array_param(id)
    }
}

fn number_param(id: u32) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: format!("p{id}"),
        ty: HirType::Number,
        default: None,
        decorators: vec![],
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

fn any_param(id: u32) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: format!("p{id}"),
        ty: HirType::Any,
        default: None,
        decorators: vec![],
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

/// `collect_int_valued_ta_locals` with the non-BigInt facts its production
/// caller derives from the same body, params and binding types.
fn collect(
    stmts: &[Stmt],
    params: &[Param],
    binding_types: &HashMap<u32, HirType>,
    ta_lens: &HashMap<u32, i64>,
    guarded: &HashSet<u32>,
) -> HashSet<u32> {
    // Every typed-array parameter is one a specialized entry proved.
    let mut types = binding_types.clone();
    for p in params {
        types.entry(p.id).or_insert_with(|| p.ty.clone());
    }
    let spec_ta_params = types
        .iter()
        .filter(|(_, ty)| crate::expr::typed_element::type_kind(ty).is_some())
        .map(|(id, _)| *id)
        .collect();
    let not_bigint = NotBigIntFacts::collect(stmts, params, binding_types, &HashSet::new());
    collect_int_valued_ta_locals(
        stmts,
        params,
        &types,
        IntTaInputs {
            extra_ta_lens: ta_lens,
            guarded_number_arrays: guarded,
            numeric_store_keys: &std::collections::BTreeSet::new(),
            spec_ta_params: &spec_ta_params,
            module_global_proven_types: &HashMap::new(),
            written_elsewhere: &HashSet::new(),
            ta_site_kinds: &Default::default(),
            not_bigint: &not_bigint,
        },
    )
}

/// The same with nothing proven but the element sites in `sites`.
fn collect_unproven(
    stmts: &[Stmt],
    params: &[Param],
    sites: &std::collections::BTreeMap<u32, u8>,
) -> HashSet<u32> {
    let none = HashMap::new();
    let not_bigint = NotBigIntFacts::collect(stmts, params, &none, &HashSet::new());
    collect_int_valued_ta_locals(
        stmts,
        params,
        &none,
        IntTaInputs {
            extra_ta_lens: &HashMap::new(),
            guarded_number_arrays: &HashSet::new(),
            numeric_store_keys: &std::collections::BTreeSet::new(),
            spec_ta_params: &HashSet::new(),
            module_global_proven_types: &HashMap::new(),
            written_elsewhere: &HashSet::new(),
            ta_site_kinds: sites,
            not_bigint: &not_bigint,
        },
    )
}

fn run(stmts: &[Stmt], params: &[Param]) -> HashSet<u32> {
    collect(
        stmts,
        params,
        &HashMap::new(),
        &HashMap::new(),
        &HashSet::new(),
    )
}

#[test]
fn bcrypt_feistel_accumulator_is_eligible() {
    // arr:Int32Array (0), off:number (1)
    //   let l = arr[off];        // int-TA read init (SEED, possibly OOB)
    //   l = l ^ 0x12345678;      // bitwise
    //   arr[off] = l;            // int-TA store value (coercing)
    let params = [int32_array_param(0), number_param(1)];
    let stmts = vec![
        let_stmt(9, HirType::Any, Some(idx_get(0, Expr::LocalGet(1)))),
        set(9, xor(Expr::LocalGet(9), Expr::Integer(0x1234_5678))),
        Stmt::Expr(Expr::PutValueSet {
            target: Box::new(Expr::LocalGet(0)),
            key: Box::new(Expr::LocalGet(1)),
            value: Box::new(Expr::LocalGet(9)),
            receiver: Box::new(Expr::LocalGet(0)),
            strict: false,
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        }),
    ];
    let got = run(&stmts, &params);
    assert!(got.contains(&9), "feistel accumulator missing: {got:?}");
}

#[test]
fn additive_write_excludes_local() {
    // `n = arr[i]; n = n + arr[j];` — the additive write can overflow i32, so
    // `n` must NOT be admitted (mirrors `_encipher`'s `n`).
    let params = [int32_array_param(0), number_param(1)];
    let stmts = vec![
        let_stmt(8, HirType::Number, Some(Expr::Integer(0))),
        set(8, idx_get(0, Expr::LocalGet(1))),
        set(
            8,
            bin(
                BinaryOp::Add,
                Expr::LocalGet(8),
                idx_get(0, Expr::LocalGet(1)),
            ),
        ),
    ];
    let got = run(&stmts, &params);
    assert!(
        !got.contains(&8),
        "additive local wrongly admitted: {got:?}"
    );
}

#[test]
fn console_log_style_observation_excludes_local() {
    // `let x = arr[off]; f(x);` — `x` observed as a call argument (where
    // undefined-vs-integer is distinguishable) must be excluded.
    let params = [int32_array_param(0), number_param(1)];
    let stmts = vec![
        let_stmt(5, HirType::Any, Some(idx_get(0, Expr::LocalGet(1)))),
        Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(42)),
            args: vec![Expr::LocalGet(5)],
            type_args: vec![],
            byte_offset: 0,
            callee_text: None,
        }),
    ];
    let got = run(&stmts, &params);
    assert!(
        !got.contains(&5),
        "call-arg-observed local wrongly admitted: {got:?}"
    );
}

#[test]
fn bare_index_observation_excludes_local() {
    // `let x = arr[off]; let y = arr[x];` — `x` used as a *bare* array index is
    // NOT a ToInt32-coercing context (`arr[undefined]` != `arr[0]`), so exclude.
    let params = [int32_array_param(0), number_param(1)];
    let stmts = vec![
        let_stmt(5, HirType::Any, Some(idx_get(0, Expr::LocalGet(1)))),
        let_stmt(6, HirType::Any, Some(idx_get(0, Expr::LocalGet(5)))),
    ];
    let got = run(&stmts, &params);
    assert!(
        !got.contains(&5),
        "bare-index-observed local wrongly admitted: {got:?}"
    );
}

#[test]
fn return_observation_excludes_local() {
    // `let x = arr[off]; return x;` — a bare return observes undefined-vs-int.
    let params = [int32_array_param(0), number_param(1)];
    let stmts = vec![
        let_stmt(5, HirType::Any, Some(idx_get(0, Expr::LocalGet(1)))),
        Stmt::Return(Some(Expr::LocalGet(5)), 0),
    ];
    let got = run(&stmts, &params);
    assert!(
        !got.contains(&5),
        "returned local wrongly admitted: {got:?}"
    );
}

#[test]
fn returned_bitwise_result_keeps_local_eligible() {
    // `let x = arr[off]; x = x ^ 7; return (x & 0xff);` — `x` itself is only
    // read in bitwise ops; the *result* of a bitwise op (always defined) is
    // returned, so `x` stays eligible.
    let params = [int32_array_param(0), number_param(1)];
    let stmts = vec![
        let_stmt(5, HirType::Any, Some(idx_get(0, Expr::LocalGet(1)))),
        set(5, xor(Expr::LocalGet(5), Expr::Integer(7))),
        Stmt::Return(
            Some(bin(
                BinaryOp::BitAnd,
                Expr::LocalGet(5),
                Expr::Integer(0xff),
            )),
            0,
        ),
    ];
    let got = run(&stmts, &params);
    assert!(
        got.contains(&5),
        "bitwise-only local wrongly excluded: {got:?}"
    );
}

fn assert_byte_read_uses_observation_constrained_i32_proof(read: Expr) {
    let bare_push = vec![
        let_stmt(5, HirType::Any, Some(read.clone())),
        Stmt::Expr(Expr::ArrayPush {
            array_id: 6,
            value: Box::new(Expr::LocalGet(5)),
            field_writeback: None,
        }),
    ];
    let ordinary = super::super::integer_locals::collect_integer_locals(
        &bare_push,
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
    );
    assert!(
        !ordinary.contains(&5),
        "an OOB-capable byte read must not enter the unconditional proof: {ordinary:?}"
    );
    assert!(
        !run(&bare_push, &[typed_param(0, "Uint8Array")]).contains(&5),
        "a bare push observes undefined-vs-zero"
    );

    let coerced = vec![
        let_stmt(5, HirType::Any, Some(read)),
        Stmt::Return(
            Some(bin(BinaryOp::BitOr, Expr::LocalGet(5), Expr::Integer(0))),
            0,
        ),
    ];
    assert!(
        run(&coerced, &[typed_param(0, "Uint8Array")]).contains(&5),
        "a ToInt32-only observation should retain the byte-read i32 image"
    );
}

#[test]
fn uint8array_read_uses_observation_constrained_i32_proof() {
    // `u8[99]` is `undefined`, not the byte accessor's native `0` sentinel.
    // A bare array push observes that distinction, while `u8[99] | 0` does
    // not. The ordinary integer proof must reject both; only this analysis may
    // recover the coercing case.
    assert_byte_read_uses_observation_constrained_i32_proof(u8_get(0, Expr::Integer(99)));
}

#[test]
fn buffer_read_uses_observation_constrained_i32_proof() {
    // Buffer has the same OOB value contract and native byte sentinel as
    // Uint8Array, so it must follow the same representation proof.
    assert_byte_read_uses_observation_constrained_i32_proof(Expr::BufferIndexGet {
        element_offset: 0,
        buffer: Box::new(Expr::LocalGet(0)),
        index: Box::new(Expr::Integer(99)),
    });
}

#[test]
fn guarded_number_array_seed_is_native_after_bitwise_normalization() {
    // A specialized entry has runtime-proven `values: number[]` even though
    // the source parameter is `any`.  The initial element may be fractional
    // (or undefined OOB), but its first observation is `ToInt32`-coercing.
    // After the bitwise write, a bare plain-array store observes an exact i32.
    let params = [any_param(0)];
    let stmts = vec![
        let_stmt(5, HirType::Any, Some(idx_get(0, Expr::Integer(0)))),
        set(5, xor(Expr::LocalGet(5), Expr::Integer(7))),
        Stmt::Expr(Expr::IndexSet {
            object: Box::new(Expr::LocalGet(0)),
            index: Box::new(Expr::Integer(0)),
            value: Box::new(Expr::LocalGet(5)),
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        }),
    ];
    let guarded = HashSet::from([0]);
    let got = collect(&stmts, &params, &HashMap::new(), &HashMap::new(), &guarded);
    assert!(
        got.contains(&5),
        "guarded number-array accumulator missing: {got:?}"
    );

    let unguarded = run(&stmts, &params);
    assert!(
        !unguarded.contains(&5),
        "an erasable number[] claim must not seed the proof: {unguarded:?}"
    );
}

#[test]
fn guarded_number_array_bare_read_before_normalization_is_rejected() {
    let params = [any_param(0)];
    let stmts = vec![
        let_stmt(5, HirType::Any, Some(idx_get(0, Expr::Integer(0)))),
        let_stmt(6, HirType::Any, Some(Expr::LocalGet(5))),
        set(5, xor(Expr::LocalGet(5), Expr::Integer(7))),
    ];
    let guarded = HashSet::from([0]);
    let got = collect(&stmts, &params, &HashMap::new(), &HashMap::new(), &guarded);
    assert!(
        !got.contains(&5),
        "a pre-normalization bare read must remain observable: {got:?}"
    );
}

#[test]
fn conditional_bitwise_normalization_does_not_dominate_later_read() {
    let params = [any_param(0)];
    let stmts = vec![
        let_stmt(5, HirType::Any, Some(idx_get(0, Expr::Integer(0)))),
        Stmt::If {
            condition: Expr::Bool(true),
            then_branch: vec![set(5, xor(Expr::LocalGet(5), Expr::Integer(7)))],
            else_branch: None,
        },
        Stmt::Return(Some(Expr::LocalGet(5)), 0),
    ];
    let guarded = HashSet::from([0]);
    let got = collect(&stmts, &params, &HashMap::new(), &HashMap::new(), &guarded);
    assert!(
        !got.contains(&5),
        "one-branch normalization must not license a later bare read: {got:?}"
    );
}

#[test]
fn unreachable_nested_normalization_does_not_license_later_read() {
    let params = [any_param(0)];
    let stmts = vec![
        let_stmt(5, HirType::Any, Some(idx_get(0, Expr::Integer(0)))),
        Stmt::DoWhile {
            body: vec![
                Stmt::Break,
                set(5, xor(Expr::LocalGet(5), Expr::Integer(7))),
            ],
            condition: Expr::Bool(false),
        },
        Stmt::Return(Some(Expr::LocalGet(5)), 0),
    ];
    let guarded = HashSet::from([0]);
    let got = collect(&stmts, &params, &HashMap::new(), &HashMap::new(), &guarded);
    assert!(
        !got.contains(&5),
        "a nested normalization bypassed by break must not dominate: {got:?}"
    );
}

#[test]
fn plain_array_store_value_excludes_local() {
    // Storing into a plain (non-typed) array does NOT coerce to ToInt32, so a
    // candidate used as such a store value is excluded. Here `arr2` is an
    // untyped local (no declared int-TA type), so `arr2[i] = x` is non-coercing.
    let params = [int32_array_param(0), number_param(1)];
    let stmts = vec![
        // arr2: untyped local (id 7), holds some object/array
        let_stmt(7, HirType::Any, Some(Expr::Integer(0))),
        let_stmt(5, HirType::Any, Some(idx_get(0, Expr::LocalGet(1)))),
        Stmt::Expr(Expr::IndexSet {
            object: Box::new(Expr::LocalGet(7)),
            index: Box::new(Expr::LocalGet(1)),
            value: Box::new(Expr::LocalGet(5)),
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        }),
    ];
    let got = run(&stmts, &params);
    assert!(
        !got.contains(&5),
        "plain-array store value wrongly admitted: {got:?}"
    );
}

#[test]
fn update_target_excluded() {
    // `let x = arr[off]; x++;` — `++` is not modeled as a safe write.
    let params = [int32_array_param(0), number_param(1)];
    let stmts = vec![
        let_stmt(5, HirType::Any, Some(idx_get(0, Expr::LocalGet(1)))),
        Stmt::Expr(Expr::Update {
            id: 5,
            op: UpdateOp::Increment,
            prefix: false,
        }),
    ];
    let got = run(&stmts, &params);
    assert!(!got.contains(&5), "++ target wrongly admitted: {got:?}");
}

#[test]
fn non_int_kind_typed_array_read_not_seeded() {
    // Float64Array element reads are not int-kind; a local seeded only from one
    // is not a candidate (no int-TA-read write → never seeded).
    let mut binding_types = HashMap::new();
    binding_types.insert(0u32, HirType::Named("Float64Array".to_string()));
    let params = [number_param(1)];
    let stmts = vec![
        let_stmt(5, HirType::Any, Some(idx_get(0, Expr::LocalGet(1)))),
        set(5, xor(Expr::LocalGet(5), Expr::Integer(3))),
    ];
    let got = collect(
        &stmts,
        &params,
        &binding_types,
        &HashMap::new(),
        &HashSet::new(),
    );
    assert!(
        !got.contains(&5),
        "float64 read wrongly seeded a candidate: {got:?}"
    );
}

/// Masked read on a constant-length receiver: `S[x >>> 24]`-style, provably
/// in-bounds (window ⊂ [0, len)).
fn masked_read(arr_id: u32, src: Expr, shift: i64) -> Expr {
    idx_get(arr_id, bin(BinaryOp::UShr, src, Expr::Integer(shift)))
}

#[test]
fn wrap_i32_additive_chain_with_proven_operands_is_admitted() {
    // The `_encipher` `n` shape: straight-line additive chain whose TA-read
    // operands carry static windows within a KNOWN constant length.
    //   var n;              (Let n = undefined — hoisted var seed)
    //   n = S[l >>> 24];    (possibly-OOB whole-write: seed rule)
    //   n = n + S[l >>> 24];   (additive: operand window [0,255] < 1024)
    //   n = n ^ S[l >>> 24];
    //   l = l ^ n;          (n observed only in bitwise)
    let params = [int32_array_param(0), number_param(1)];
    let mut lens = HashMap::new();
    lens.insert(0u32, 1024i64);
    let stmts = vec![
        let_stmt(9, HirType::Any, Some(Expr::Undefined)),
        let_stmt(8, HirType::Any, Some(idx_get(0, Expr::LocalGet(1)))),
        set(9, masked_read(0, Expr::LocalGet(8), 24)),
        set(
            9,
            bin(
                BinaryOp::Add,
                Expr::LocalGet(9),
                masked_read(0, Expr::LocalGet(8), 24),
            ),
        ),
        set(
            9,
            xor(Expr::LocalGet(9), masked_read(0, Expr::LocalGet(8), 24)),
        ),
        set(8, xor(Expr::LocalGet(8), Expr::LocalGet(9))),
    ];
    let got = collect(&stmts, &params, &HashMap::new(), &lens, &HashSet::new());
    assert!(
        got.contains(&9),
        "wrap-i32 additive accumulator wrongly excluded: {got:?}"
    );
    assert!(got.contains(&8), "feistel half wrongly excluded: {got:?}");
}

#[test]
fn wrap_i32_additive_inside_loop_is_rejected() {
    // The same additive write INSIDE a loop: unbounded accumulation makes the
    // true f64 value exceed 2^53 (rounding), diverging from the wrapped image.
    let params = [int32_array_param(0), number_param(1)];
    let mut lens = HashMap::new();
    lens.insert(0u32, 1024i64);
    let stmts = vec![
        let_stmt(9, HirType::Any, Some(idx_get(0, Expr::LocalGet(1)))),
        Stmt::While {
            condition: Expr::Bool(true),
            body: vec![set(
                9,
                bin(
                    BinaryOp::Add,
                    Expr::LocalGet(9),
                    masked_read(0, Expr::Integer(0x7fff_ffff), 24),
                ),
            )],
        },
    ];
    let got = collect(&stmts, &params, &HashMap::new(), &lens, &HashSet::new());
    assert!(
        !got.contains(&9),
        "loop-carried additive chain wrongly admitted: {got:?}"
    );
}

#[test]
fn wrap_i32_candidate_as_bare_index_is_rejected() {
    // A wrapped image used as a BARE index could alias a different element
    // than the true out-of-range value — index positions stay disqualifying.
    let params = [int32_array_param(0), number_param(1)];
    let mut lens = HashMap::new();
    lens.insert(0u32, 1024i64);
    let stmts = vec![
        let_stmt(9, HirType::Any, Some(idx_get(0, Expr::LocalGet(1)))),
        set(
            9,
            bin(
                BinaryOp::Add,
                Expr::LocalGet(9),
                masked_read(0, Expr::LocalGet(1), 24),
            ),
        ),
        let_stmt(10, HirType::Any, Some(idx_get(0, Expr::LocalGet(9)))),
    ];
    let got = collect(&stmts, &params, &HashMap::new(), &lens, &HashSet::new());
    assert!(
        !got.contains(&9),
        "bare-index wrap-i32 candidate wrongly admitted: {got:?}"
    );
}

#[test]
fn wrap_i32_additive_operand_with_possibly_undefined_value_is_rejected() {
    // The operand's LAST write before the additive step is a possibly-OOB
    // read (dynamic index): its true value can be `undefined`, and
    // `undefined + 1` is NaN (→ ToInt32 0) while the wrapped image would be
    // `0 + 1 == 1` — the flow leg must reject the additive write even though
    // the operand IS a pool member.
    let params = [int32_array_param(0), number_param(1)];
    let mut lens = HashMap::new();
    lens.insert(0u32, 1024i64);
    let stmts = vec![
        // let m = S[off];        (possibly OOB — seeds m, but NOT numberish)
        let_stmt(9, HirType::Any, Some(idx_get(0, Expr::LocalGet(1)))),
        // let n = m + S[0 >>> 24];  (additive with non-numberish operand m)
        let_stmt(
            10,
            HirType::Any,
            Some(bin(
                BinaryOp::Add,
                Expr::LocalGet(9),
                masked_read(0, Expr::Integer(0), 24),
            )),
        ),
        set(10, xor(Expr::LocalGet(10), Expr::Integer(1))),
        set(9, xor(Expr::LocalGet(9), Expr::Integer(1))),
    ];
    let got = collect(&stmts, &params, &HashMap::new(), &lens, &HashSet::new());
    assert!(
        !got.contains(&10),
        "additive over possibly-undefined operand wrongly admitted: {got:?}"
    );
    // m is disqualified too: once n's additive write is inadmissible, n is no
    // longer a candidate, so m's read inside `m + S[...]` is an ordinary
    // NON-coercing observation (rule 2) — its true `undefined` would be
    // distinguishable there.
    assert!(
        !got.contains(&9),
        "operand read in a non-candidate additive position must disqualify: {got:?}"
    );
}

#[test]
fn wrap_i32_additive_operand_reset_in_bounds_is_admitted() {
    // Same shape, but the operand is RESET by an in-bounds-proven read before
    // the additive step (the enc_real `n = S[l >>> 24]; n += S[...]` flow) —
    // the flow leg must keep it.
    let params = [int32_array_param(0), number_param(1)];
    let mut lens = HashMap::new();
    lens.insert(0u32, 1024i64);
    let stmts = vec![
        let_stmt(9, HirType::Any, Some(Expr::Undefined)),
        // reset: in-bounds-proven (window [0,255] < 1024)
        set(9, masked_read(0, Expr::LocalGet(1), 24)),
        set(
            9,
            bin(
                BinaryOp::Add,
                Expr::LocalGet(9),
                masked_read(0, Expr::LocalGet(1), 24),
            ),
        ),
        set(9, xor(Expr::LocalGet(9), Expr::Integer(1))),
    ];
    let got = collect(&stmts, &params, &HashMap::new(), &lens, &HashSet::new());
    assert!(
        got.contains(&9),
        "in-bounds-reset additive accumulator wrongly rejected: {got:?}"
    );
}

#[test]
fn wrap_i32_additive_without_length_proof_is_rejected() {
    // No known constant length for the receiver → the TA-read ADD operand
    // could be an OOB `undefined` (true value NaN-poisons the chain, wrapped
    // image would not) — inadmissible.
    let params = [int32_array_param(0), number_param(1)];
    let stmts = vec![
        let_stmt(9, HirType::Any, Some(idx_get(0, Expr::LocalGet(1)))),
        set(
            9,
            bin(
                BinaryOp::Add,
                Expr::LocalGet(9),
                masked_read(0, Expr::LocalGet(1), 24),
            ),
        ),
        set(9, xor(Expr::LocalGet(9), Expr::Integer(1))),
    ];
    let got = collect(
        &stmts,
        &params,
        &HashMap::new(),
        &HashMap::new(),
        &HashSet::new(),
    );
    assert!(
        !got.contains(&9),
        "length-unproven additive operand wrongly admitted: {got:?}"
    );
}

/// #10418: `a & b` over two operands that may be BigInts computes a BigInt, so
/// it is not an exact i32 write — the slot would truncate it to `0`. One
/// provably-Number operand (a literal, or another candidate) restores it.
#[test]
fn bigint_capable_bitwise_write_is_not_an_i32_write() {
    // arr:Int32Array (0), a (1), b (2) untyped
    //   let x = arr[0]; x = a & b; arr[1] = x;
    let params = [int32_array_param(0), any_param(1), any_param(2)];
    let store = |id: u32| {
        Stmt::Expr(Expr::IndexSet {
            object: Box::new(Expr::LocalGet(0)),
            index: Box::new(Expr::Integer(1)),
            value: Box::new(Expr::LocalGet(id)),
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })
    };
    let bigint_capable = vec![
        let_stmt(9, HirType::Any, Some(idx_get(0, Expr::Integer(0)))),
        set(
            9,
            bin(BinaryOp::BitAnd, Expr::LocalGet(1), Expr::LocalGet(2)),
        ),
        store(9),
    ];
    let got = run(&bigint_capable, &params);
    assert!(
        !got.contains(&9),
        "a possibly-BigInt `a & b` write must not admit an i32 slot: {got:?}"
    );

    // `a & 0xff` is a Number (a BigInt `a` throws), so the slot stays.
    let masked = vec![
        let_stmt(9, HirType::Any, Some(idx_get(0, Expr::Integer(0)))),
        set(
            9,
            bin(BinaryOp::BitAnd, Expr::LocalGet(1), Expr::Integer(0xff)),
        ),
        store(9),
    ];
    let got = run(&masked, &params);
    assert!(
        got.contains(&9),
        "literal-masked write lost its slot: {got:?}"
    );

    // `x ^ a` where `x` is itself a candidate: the candidate operand proves it.
    let accumulator = vec![
        let_stmt(9, HirType::Any, Some(idx_get(0, Expr::Integer(0)))),
        set(9, xor(Expr::LocalGet(9), Expr::LocalGet(1))),
        store(9),
    ];
    let got = run(&accumulator, &params);
    assert!(
        got.contains(&9),
        "candidate-operand write lost its slot: {got:?}"
    );
}

#[test]
fn typed_store_named_rhs_preserves_an_out_of_bounds_read() {
    let params = [int32_array_param(0), number_param(1)];
    let stmts = vec![
        let_stmt(9, HirType::Any, Some(idx_get(0, Expr::LocalGet(1)))),
        Stmt::Expr(Expr::IndexSet {
            object: Box::new(Expr::LocalGet(0)),
            index: Box::new(Expr::String("mark".into())),
            value: Box::new(Expr::LocalGet(9)),
            element_offset: 42,
            byte_offset: 0,
            byte_end: 0,
        }),
    ];
    assert!(!run(&stmts, &params).contains(&9));
}

#[test]
fn unsigned_normalization_does_not_license_a_bare_read() {
    // `let x = arr[off]; x = x >>> 0; return x;` — `>>> 0` can exceed i32,
    // while `>>> 1` cannot.
    let params = [int32_array_param(0), number_param(1)];
    let program = |shift| {
        vec![
            let_stmt(5, HirType::Any, Some(idx_get(0, Expr::LocalGet(1)))),
            set(
                5,
                bin(BinaryOp::UShr, Expr::LocalGet(5), Expr::Integer(shift)),
            ),
            Stmt::Return(Some(Expr::LocalGet(5)), 0),
        ]
    };
    assert!(!run(&program(0), &params).contains(&5));
    assert!(run(&program(1), &params).contains(&5));
}

/// `const b = p0[9]` (site 11), used as `use_of(o[0] = b)` (site 12) with `o`
/// = parameter 1 of class `store`.
fn stored(store: &str, use_of: impl Fn(Expr) -> Stmt) -> (Vec<Stmt>, [Param; 2]) {
    let mut read = idx_get(0, Expr::Integer(9));
    if let Expr::IndexGet { element_offset, .. } = &mut read {
        *element_offset = 11;
    }
    let store_expr = Expr::PutValueSet {
        target: Box::new(Expr::LocalGet(1)),
        key: Box::new(Expr::Integer(0)),
        value: Box::new(Expr::LocalGet(9)),
        receiver: Box::new(Expr::LocalGet(1)),
        strict: true,
        element_offset: 12,
        byte_offset: 0,
        byte_end: 0,
    };
    let stmts = vec![let_stmt(9, HirType::Any, Some(read)), use_of(store_expr)];
    (stmts, [int32_array_param(0), typed_param(1, store)])
}

#[test]
fn only_a_discarded_store_is_a_toint32_use() {
    let admitted = |use_of: &dyn Fn(Expr) -> Stmt| {
        let (stmts, params) = stored("Uint8Array", use_of);
        run(&stmts, &params).contains(&9)
    };
    let for_update = |update: Expr| Stmt::For {
        init: None,
        condition: None,
        update: Some(update),
        body: vec![],
    };
    assert!(admitted(&Stmt::Expr));
    assert!(admitted(&for_update));
    assert!(admitted(&|e| Stmt::Return(
        Some(Expr::Sequence(vec![e, Expr::Integer(1)])),
        0
    )));
    // The value of `o[0] = b` is `b`: `undefined` past the end.
    assert!(!admitted(&|e| Stmt::Return(Some(e), 0)));
    assert!(!admitted(&|e| let_stmt(7, HirType::Any, Some(e))));
    assert!(!admitted(&|e| Stmt::Throw(e)));
    assert!(!admitted(&|e| set(7, e)));
    assert!(!admitted(&|e| Stmt::Return(
        Some(Expr::Sequence(vec![Expr::Integer(1), e])),
        0
    )));
    assert!(!admitted(&|e| Stmt::While {
        condition: e,
        body: vec![]
    }));
    // `p[0] = o[0] = b`: the inner store's value is stored.
    assert!(!admitted(&|e| Stmt::Expr(Expr::PutValueSet {
        target: Box::new(Expr::LocalGet(1)),
        key: Box::new(Expr::Integer(0)),
        value: Box::new(e),
        receiver: Box::new(Expr::LocalGet(1)),
        strict: true,
        element_offset: 13,
        byte_offset: 0,
        byte_end: 0,
    })));
}

#[test]
fn only_a_wrapping_integer_store_is_a_toint32_use() {
    for (class, admitted) in [
        ("Int8Array", true),
        ("Uint8Array", true),
        ("Int16Array", true),
        ("Uint16Array", true),
        ("Int32Array", true),
        ("Uint8ClampedArray", false),
        ("Float32Array", false),
        ("Float64Array", false),
        ("BigInt64Array", false),
    ] {
        let (stmts, params) = stored(class, Stmt::Expr);
        assert_eq!(run(&stmts, &params).contains(&9), admitted, "{class}");
    }
}

#[test]
fn an_annotation_proves_neither_the_source_nor_the_target() {
    let (stmts, params) = stored("Uint8Array", Stmt::Expr);
    let admitted = |sites: &[(u32, u8)]| {
        collect_unproven(&stmts, &params, &sites.iter().copied().collect()).contains(&9)
    };
    assert!(admitted(&[(11, 4), (12, 1)]), "both sites are proven");
    assert!(!admitted(&[]));
    assert!(!admitted(&[(11, 4)]), "the target is only declared");
    assert!(!admitted(&[(12, 1)]), "the source is only declared");
    assert!(!admitted(&[(11, 4), (12, 7)]), "a Float64Array target");
    assert!(!admitted(&[(11, 7), (12, 1)]), "a Float64Array source");
}

#[test]
fn a_construction_proves_a_receiver_unless_another_write_does_not() {
    let int32 = |mutable_to: Option<Expr>| {
        let construct = Expr::TypedArrayNew {
            kind: perry_hir::TYPED_ARRAY_KIND_INT32,
            arg: Some(Box::new(Expr::Integer(4))),
        };
        let mut stmts = vec![let_stmt(
            3,
            HirType::Named("Int32Array".into()),
            Some(construct),
        )];
        stmts.extend(mutable_to.map(|e| set(3, e)));
        constructed_kinds(
            &stmts,
            &HashMap::new(),
            &HashSet::new(),
            &HashMap::new(),
            &HashSet::new(),
        )
        .get(&3)
        .copied()
    };
    assert_eq!(int32(None), Some(4));
    assert_eq!(int32(Some(Expr::LocalGet(8))), None);
    assert_eq!(
        int32(Some(Expr::Uint8ArrayNew(Some(Box::new(Expr::Integer(4)))))),
        None
    );
}
