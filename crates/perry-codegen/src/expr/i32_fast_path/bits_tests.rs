//! #7232: the exactness proof an i32-native chain has to carry.
//!
//! An i32-native chain computes the exact two's-complement low 32 bits of the
//! integer result. JS evaluates the same chain in doubles, rounding at every
//! operator. They agree only while each intermediate is exactly representable
//! as a double (`|v| <= 2^53`), which is what [`i32_chain_magnitude_bits`]
//! proves.
//!
//! Sabotage, both directions:
//!
//! * Widen `F64_EXACT_INTEGER_BITS` past 53 (or drop the `f64_exact_bits` cap
//!   from `combine_i32_chain_bits`) and the `*_diverges_*` tests go green while
//!   the compiler goes back to printing 654583775 for the issue's LCG step.
//! * Drop the `BitAnd` / `Shr`-`UShr` tightening and the `*_stays_exact_*`
//!   tests go red — masked and shifted hash mixing would leave the fast path
//!   for no correctness reason.
//! * Drop the `Unary { BitNot }` arm and `bitnot_admits_what_xor_minus_one_admits`
//!   goes red — one `~` would push its whole chain back onto the f64 path
//!   (#10512).

use std::collections::{HashMap, HashSet};

use perry_hir::{BinaryOp, Expr, UnaryOp};

use super::{FlatConstInfo, I32ChainEnv, i32_chain_magnitude_bits};

/// An environment whose only fact is "locals 1..=4 are integer-valued".
struct Tables {
    i32_slots: HashMap<u32, String>,
    flat_const_arrays: HashMap<u32, FlatConstInfo>,
    array_row_aliases: HashMap<u32, (u32, String)>,
    integer_locals: HashSet<u32>,
    const_number_locals: HashMap<u32, f64>,
    empty_fns: HashSet<u32>,
}

impl Tables {
    fn new() -> Self {
        Self {
            i32_slots: HashMap::new(),
            flat_const_arrays: HashMap::new(),
            array_row_aliases: HashMap::new(),
            integer_locals: (1..=4).collect(),
            // Local 4 is `const K = 100`, a numeric-literal binding whose
            // magnitude is exactly known (7 bits).
            const_number_locals: HashMap::from([(4, 100.0)]),
            empty_fns: HashSet::new(),
        }
    }

    fn env(&self) -> I32ChainEnv<'_> {
        I32ChainEnv {
            i32_slots: &self.i32_slots,
            flat_const_arrays: &self.flat_const_arrays,
            array_row_aliases: &self.array_row_aliases,
            integer_locals: &self.integer_locals,
            const_number_locals: &self.const_number_locals,
            clamp3_fns: &self.empty_fns,
            clamp_u8_fns: &self.empty_fns,
            integer_returning_fns: &self.empty_fns,
            i32_identity_fns: &self.empty_fns,
            unsigned_locals: &self.empty_fns,
            fact_consts: None,
        }
    }
}

fn bits(e: &Expr) -> Option<u32> {
    let tables = Tables::new();
    i32_chain_magnitude_bits(e, tables.env())
}

fn bin(op: BinaryOp, left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn mul(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::Mul, left, right)
}

fn add(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::Add, left, right)
}

fn and(left: Expr, right: Expr) -> Expr {
    bin(BinaryOp::BitAnd, left, right)
}

/// `x`, an integer-valued local: i32-shaped, magnitude unknown beyond 2^32.
fn x() -> Expr {
    Expr::LocalGet(1)
}

fn y() -> Expr {
    Expr::LocalGet(2)
}

/// `const K = 100` — an integer-valued local whose magnitude is 7 bits, not
/// the 32-bit default.
fn k() -> Expr {
    Expr::LocalGet(4)
}

fn byte() -> Expr {
    Expr::Uint8ArrayGet {
        element_offset: 0,
        array: Box::new(Expr::LocalGet(3)),
        index: Box::new(Expr::Integer(0)),
    }
}

// ---------------------------------------------------------------------------
// The bug: a product past 2^53 must leave the exact-integer path.
// ---------------------------------------------------------------------------

/// The issue's own expression: `(x * 1103515245 + 12345) & 0x7fffffff`.
/// 32 + 31 = 63 bits of product — past 2^53, so JS has already rounded and an
/// exact `mul i32` would read low bits the double discarded.
#[test]
fn lcg_step_diverges_and_is_rejected() {
    let step = and(
        add(mul(x(), Expr::Integer(1103515245)), Expr::Integer(12345)),
        Expr::Integer(0x7fffffff),
    );
    assert_eq!(bits(&step), None);
    // Every sub-chain that contains the product is rejected with it, so no
    // consumer can pick up a half-exact intermediate.
    assert_eq!(bits(&mul(x(), Expr::Integer(1103515245))), None);
    assert_eq!(
        bits(&add(
            mul(x(), Expr::Integer(1103515245)),
            Expr::Integer(12345)
        )),
        None
    );
}

/// Two i32-range locals multiplied: 64 bits, rejected. This is the general
/// `i * size` / `i * i` shape, which is only exact because the *runtime*
/// values are small — nothing here proves that.
#[test]
fn unbounded_local_square_diverges_and_is_rejected() {
    assert_eq!(bits(&mul(x(), y())), None);
}

/// The cap applies to `Add`/`Sub` too, not just `Mul`: two products that are
/// each exactly at the ceiling sum to 2^54.
#[test]
fn sum_of_two_ceiling_products_is_rejected() {
    // (x & 0x3fffff) * (y & 0x7fffffff) == 22 + 31 == 53 bits: admitted.
    let p = mul(
        and(x(), Expr::Integer(0x3fffff)),
        and(y(), Expr::Integer(0x7fffffff)),
    );
    assert_eq!(bits(&p), Some(53));
    // ...but their sum could reach 2^54.
    assert_eq!(bits(&add(p.clone(), p)), None);
}

/// The exactness boundary itself, from both sides.
#[test]
fn boundary_at_2_pow_53() {
    let exact = mul(
        and(x(), Expr::Integer(0x3fffff)),   // 22 bits
        and(y(), Expr::Integer(0x7fffffff)), // 31 bits
    );
    assert_eq!(bits(&exact), Some(53));
    let one_bit_wider = mul(
        and(x(), Expr::Integer(0x7fffff)),   // 23 bits
        and(y(), Expr::Integer(0x7fffffff)), // 31 bits
    );
    assert_eq!(bits(&one_bit_wider), None);
}

// ---------------------------------------------------------------------------
// The other direction: chains that ARE f64-exact must stay on the fast path.
// ---------------------------------------------------------------------------

/// Java-style string hashing, `h * 31 + c`: 32 + 5 = 37 bits, comfortably
/// exact. Rejecting this would deoptimize every small-multiplier accumulator.
#[test]
fn small_multiplier_stays_exact() {
    assert_eq!(bits(&mul(x(), Expr::Integer(31))), Some(37));
    assert_eq!(bits(&add(mul(x(), Expr::Integer(31)), y())), Some(38));
}

/// `Math.imul` is *defined* as an exact low-32 multiply, so it is exempt from
/// the rounding rule and its result is an i32 — even with a `>i32::MAX`
/// literal operand and even when the true product is astronomically large.
#[test]
fn math_imul_is_exempt_from_the_rounding_rule() {
    let imul = Expr::MathImul(Box::new(x()), Box::new(Expr::Integer(1103515245)));
    assert_eq!(bits(&imul), Some(32));
    let mixer = Expr::MathImul(Box::new(x()), Box::new(Expr::Integer(0x9e3779b1)));
    assert_eq!(bits(&mixer), Some(32));
    // ...and an imul result feeds an ordinary chain as a 32-bit leaf.
    assert_eq!(bits(&add(imul, Expr::Integer(1))), Some(33));
}

/// Masking with a non-negative literal bounds the operand by the mask, which
/// is what keeps 16x16 mixing on the exact path.
#[test]
fn masked_operands_stay_exact() {
    assert_eq!(bits(&and(x(), Expr::Integer(0xffff))), Some(16));
    assert_eq!(
        bits(&mul(
            and(x(), Expr::Integer(0xffff)),
            and(y(), Expr::Integer(0xffff))
        )),
        Some(32)
    );
}

/// An unsigned/signed shift by a literal count drops that many bits, which is
/// what keeps `(h >>> 16) * K` mixing on the exact path.
#[test]
fn shifted_operands_stay_exact() {
    let hi = bin(BinaryOp::UShr, x(), Expr::Integer(16));
    assert_eq!(bits(&hi), Some(16));
    assert_eq!(bits(&mul(hi, Expr::Integer(0x5bd1e995))), Some(47));
    let arith = bin(BinaryOp::Shr, y(), Expr::Integer(24));
    assert_eq!(bits(&arith), Some(8));
    // A non-literal count keeps the untightened 32.
    assert_eq!(bits(&bin(BinaryOp::UShr, x(), y())), Some(32));
}

/// A byte load with no bounds proof is `undefined` out of range: NaN under
/// `+ - *`, but 0 under a ToInt32 operator, which is what its i32 lowering
/// reads. So it is an 8-bit leaf only as the direct operand of `& | ^ << >>
/// >>>`, `~` or `Math.imul`; under arithmetic (or alone) it needs the region's
/// > > > bounds proof.
#[test]
fn unproven_byte_reads_are_leaves_only_under_toint32() {
    assert_eq!(bits(&byte()), None);
    assert_eq!(bits(&mul(byte(), byte())), None);
    assert_eq!(bits(&add(byte(), Expr::Integer(1))), None);
    assert_eq!(
        bits(&bin(
            BinaryOp::BitOr,
            add(byte(), Expr::Integer(1)),
            Expr::Integer(0)
        )),
        Some(32)
    );
    assert_eq!(bits(&and(byte(), Expr::Integer(0x0f))), Some(4));
    assert_eq!(bits(&bin(BinaryOp::BitXor, byte(), x())), Some(32));
    assert_eq!(bits(&add(and(byte(), Expr::Integer(0xff)), x())), Some(33));
    assert_eq!(bits(&bitnot(byte())), Some(32));
}

/// Bitwise results are ToInt32-wrapped, so they reset the bound to 32 and a
/// long masked chain never escalates.
#[test]
fn bitwise_resets_the_bound() {
    assert_eq!(bits(&bin(BinaryOp::BitXor, x(), y())), Some(32));
    assert_eq!(bits(&bin(BinaryOp::BitOr, x(), y())), Some(32));
    assert_eq!(bits(&bin(BinaryOp::Shl, x(), Expr::Integer(3))), Some(32));
    // `v | 0` keeps a tighter incoming bound instead of widening to 32.
    assert_eq!(
        bits(&bin(BinaryOp::BitOr, byte(), Expr::Integer(0))),
        Some(8)
    );
}

/// Leaves the chain never admitted: a `>i32::MAX` literal outside `Math.imul`
/// (its low-32 truncation is not what JS `*` computes) and a local with no
/// integer proof.
#[test]
fn unproven_leaves_are_still_rejected() {
    assert_eq!(bits(&Expr::Integer(3000000000)), None);
    assert_eq!(bits(&Expr::LocalGet(99)), None);
    assert_eq!(bits(&mul(x(), Expr::Integer(3000000000))), None);
}

/// DESIGN-FLOOR C2: `E | 0` is an exact int32 (or a TypeError) whatever `E`
/// is, so an unproven `E` makes a 32-bit leaf and the chain around it stays
/// i32: `h * 31 + (s | 0) + i` with `s` a plain double local.
#[test]
fn or_zero_of_an_unproven_operand_is_a_leaf() {
    let leaf = || bin(BinaryOp::BitOr, Expr::LocalGet(99), Expr::Integer(0));
    assert_eq!(bits(&Expr::LocalGet(99)), None);
    assert_eq!(bits(&leaf()), Some(32));
    let hash = bin(
        BinaryOp::Add,
        bin(BinaryOp::Add, mul(x(), Expr::Integer(31)), leaf()),
        y(),
    );
    assert!(bits(&hash).is_some_and(|b| b <= 53));
    // A product of two such leaves still respects the 2^53 cap.
    assert_eq!(bits(&mul(leaf(), leaf())), None);
}

/// Literal magnitudes are measured, not assumed: the bound of a literal leaf
/// is its own bit width, which is what makes `x * 31` land at 37 rather than
/// the leaf default of 64.
#[test]
fn literal_leaves_carry_their_own_width() {
    assert_eq!(bits(&Expr::Integer(0)), Some(0));
    assert_eq!(bits(&Expr::Integer(1)), Some(1));
    assert_eq!(bits(&Expr::Integer(31)), Some(5));
    assert_eq!(bits(&Expr::Integer(-31)), Some(5));
    assert_eq!(bits(&Expr::Integer(i32::MAX as i64)), Some(31));
    assert_eq!(bits(&Expr::Integer(i32::MIN as i64)), Some(32));
}

/// A `const` bound to a numeric literal carries its literal's magnitude, which
/// is what keeps the dominant strided-index shape `buf[y * WIDTH + x]` exact
/// after the cap. Delete the `const_number_locals` lookup in the `LocalGet`
/// arm and this goes red while `bench_int_arithmetic` loses half its `mul i32`.
#[test]
fn const_literal_locals_carry_their_literal_width() {
    assert_eq!(bits(&k()), Some(7));
    // `(x + -1) * WIDTH + (y + -1)` — the convolution index. The product is
    // 33 + 7 = 40 bits; the outer `Add` takes it to 41.
    let row = add(x(), Expr::Integer(-1));
    let idx = add(mul(row, k()), add(y(), Expr::Integer(-1)));
    assert_eq!(bits(&idx), Some(41));
    // A plain integer local on the same spot is 32 bits and stays rejected.
    assert_eq!(bits(&add(mul(add(x(), Expr::Integer(-1)), y()), x())), None);
}

/// A `const` whose literal is not an exact integer, or is outside i32 range,
/// falls back to the untightened 32 rather than widening the bound.
#[test]
fn const_bits_never_widen_past_the_leaf_default() {
    assert_eq!(super::const_number_magnitude_bits(100.0), Some(7));
    assert_eq!(super::const_number_magnitude_bits(0.5), None);
    assert_eq!(super::const_number_magnitude_bits(f64::NAN), None);
    assert_eq!(super::const_number_magnitude_bits(f64::INFINITY), None);
    assert_eq!(super::const_number_magnitude_bits(1e18), Some(32));
}

// ---------------------------------------------------------------------------
// #10512: `~x` is `x ^ -1`.
// ---------------------------------------------------------------------------

fn bitnot(operand: Expr) -> Expr {
    Expr::Unary {
        op: UnaryOp::BitNot,
        operand: Box::new(operand),
    }
}

/// Over a Number, `~x` and `x ^ -1` are the same operation, so the chain must
/// treat them identically — admitted exactly when the other is, with the same
/// 32-bit result bound.
#[test]
fn bitnot_admits_what_xor_minus_one_admits() {
    for operand in [
        x(),
        byte(),
        k(),
        and(x(), Expr::Integer(0xff)),
        mul(x(), Expr::Integer(31)),
        mul(x(), Expr::Integer(1103515245)),
        Expr::LocalGet(99),
        Expr::Integer(3000000000),
    ] {
        let xor = bin(BinaryOp::BitXor, operand.clone(), Expr::Integer(-1));
        assert_eq!(bits(&bitnot(operand.clone())), bits(&xor), "{operand:?}");
    }
    assert_eq!(bits(&bitnot(x())), Some(32));
    assert_eq!(bits(&bitnot(bitnot(x()))), Some(32));
}

/// The issue's shape, noble's sha256 `Chi`: `(B & C) ^ (~B & D)`, then
/// `+ i | 0`. Every node stays on the native path.
#[test]
fn sha256_chi_stays_native() {
    // B = x, C = y, D = local 3 (another integer-valued local).
    let chi = bin(
        BinaryOp::BitXor,
        and(x(), y()),
        and(bitnot(x()), Expr::LocalGet(3)),
    );
    assert_eq!(bits(&chi), Some(32));
    let t = bin(BinaryOp::BitOr, add(chi, y()), Expr::Integer(0));
    assert_eq!(bits(&t), Some(32));
}

/// `~` does not launder an inexact operand: JS rounds `x * 1103515245` before
/// ToInt32 sees it, so the product still has to leave the exact chain.
#[test]
fn bitnot_does_not_launder_an_inexact_operand() {
    assert_eq!(bits(&bitnot(mul(x(), Expr::Integer(1103515245)))), None);
    assert_eq!(
        bits(&and(
            bitnot(mul(x(), Expr::Integer(1103515245))),
            Expr::Integer(0xff)
        )),
        None
    );
}

fn neg(operand: Expr) -> Expr {
    Expr::Unary {
        op: UnaryOp::Neg,
        operand: Box::new(operand),
    }
}

fn clz32(operand: Expr) -> Expr {
    Expr::MathClz32(Box::new(operand))
}

/// R-I32-NEG-CLZ: `-x` is a chain node only as the direct operand of a
/// ToInt32 operator. Materialized, `-0` (x = 0) and 2^31 (x = -2^31) do not
/// fit an i32, and `+ - *` carry the sign of a zero into their result.
///
/// Sabotage: admit `Unary { Neg }` as a chain node of its own (the SCRIPTCRC1
/// knob) and the `None` asserts go red.
#[test]
fn neg_is_a_chain_node_only_under_toint32() {
    assert_eq!(bits(&neg(x())), None);
    assert_eq!(bits(&add(neg(x()), y())), None);
    assert_eq!(bits(&mul(neg(x()), k())), None);
    assert_eq!(bits(&bin(BinaryOp::Sub, y(), neg(x()))), None);
    assert_eq!(bits(&and(x(), neg(x()))), Some(32));
    assert_eq!(bits(&bin(BinaryOp::BitXor, neg(x()), y())), Some(32));
    assert_eq!(
        bits(&bin(BinaryOp::UShr, neg(x()), Expr::Integer(28))),
        Some(4)
    );
    assert_eq!(bits(&bin(BinaryOp::Shr, y(), neg(k()))), Some(32));
    assert_eq!(bits(&and(neg(neg(x())), Expr::Integer(0xff))), Some(8));
    // A byte read is an operand of `&` already; so is its negation.
    assert_eq!(bits(&and(neg(byte()), Expr::Integer(0xff))), Some(8));
    // `-` does not launder an inexact operand or an unproven leaf.
    assert_eq!(
        bits(&and(neg(mul(x(), Expr::Integer(1103515245))), y())),
        None
    );
    assert_eq!(bits(&and(neg(Expr::LocalGet(99)), y())), None);
}

/// R-I32-NEG-CLZ: `Math.clz32(v)` is an integer in [0, 32] whatever `v` is,
/// so it is a 6-bit leaf, and the oxipng lowest-set-byte step stays native.
///
/// Sabotage: drop the `MathClz32` arm and every assert goes red.
#[test]
fn clz32_is_a_six_bit_leaf() {
    assert_eq!(bits(&clz32(x())), Some(6));
    assert_eq!(bits(&clz32(Expr::LocalGet(99))), Some(6));
    assert_eq!(bits(&clz32(neg(x()))), Some(6));
    let lowest = and(x(), neg(x()));
    let step = bin(BinaryOp::Sub, Expr::Integer(31), clz32(lowest));
    assert_eq!(bits(&step), Some(7));
    assert_eq!(bits(&bin(BinaryOp::UShr, step, Expr::Integer(3))), Some(29));
}

/// R-CONST-LEAF: the facts' constants, keyed by local.
struct FactConsts(HashMap<u32, i64>);

impl super::FactConstLeaf for FactConsts {
    fn fact_const_leaf(&self, id: u32) -> Option<i64> {
        self.0.get(&id).copied()
    }
}

/// R-CONST-LEAF: local 9 (`c1 = 4017`, 12 bits) is a literal leaf, local 10
/// (`2^32 + 1`) is outside int32 and no leaf, and neither is in
/// `integer_locals`. The 2^53 rule applies as to a literal: `4017 * x * x`
/// (12 + 32 + 32 bits) leaves the chain, `4017 * x` stays.
#[test]
fn fact_const_is_a_literal_leaf() {
    let tables = Tables::new();
    let consts = FactConsts(HashMap::from([(9, 4017), (10, (1i64 << 32) + 1)]));
    let env = super::I32ChainEnv {
        fact_consts: Some(&consts),
        ..tables.env()
    };
    let c1 = || Expr::LocalGet(9);
    assert_eq!(i32_chain_magnitude_bits(&c1(), env), Some(12));
    assert_eq!(i32_chain_magnitude_bits(&mul(c1(), x()), env), Some(44));
    assert_eq!(
        i32_chain_magnitude_bits(&mul(mul(c1(), x()), x()), env),
        None
    );
    assert_eq!(
        i32_chain_magnitude_bits(&mul(Expr::LocalGet(10), x()), env),
        None
    );
    // Without the facts the binding is no leaf at all.
    assert_eq!(bits(&mul(c1(), x())), None);
}

/// A clamp compares its arguments, so each must be an exact int32. The low 32
/// bits of `x + x` (33 bits) and of `x >>> 0` are another number: past 2^31
/// `clampU8(x + x)` is 255, not 0. An identity helper passes its argument's
/// bound on.
#[test]
fn a_clamp_call_needs_exact_int32_arguments() {
    let tables = Tables::new();
    let only = |id: u32| HashSet::from([id]);
    let (clamp3, clamp_u8, identity) = (only(20), only(21), only(22));
    let env = super::I32ChainEnv {
        clamp3_fns: &clamp3,
        clamp_u8_fns: &clamp_u8,
        integer_returning_fns: &identity,
        i32_identity_fns: &identity,
        ..tables.env()
    };
    let call = |id: u32, args: Vec<Expr>| Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(id)),
        args,
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    };
    let bits = |e: Expr| i32_chain_magnitude_bits(&e, env);
    let sum = || bin(BinaryOp::Add, x(), x());
    let wrapped = || bin(BinaryOp::BitOr, sum(), Expr::Integer(0));
    let unsigned = || bin(BinaryOp::UShr, x(), Expr::Integer(0));
    let byte = || bin(BinaryOp::BitAnd, x(), Expr::Integer(255));
    assert_eq!(bits(call(21, vec![wrapped()])), Some(8));
    assert_eq!(bits(call(21, vec![byte()])), Some(8));
    assert_eq!(bits(call(21, vec![sum()])), None);
    assert_eq!(bits(call(21, vec![unsigned()])), None);
    assert_eq!(bits(call(21, vec![])), None);
    let zero = || Expr::Integer(0);
    assert_eq!(
        bits(call(20, vec![byte(), zero(), Expr::Integer(9)])),
        Some(8)
    );
    assert_eq!(bits(call(20, vec![sum(), zero(), Expr::Integer(9)])), None);
    assert_eq!(bits(call(20, vec![byte(), zero()])), None);
    assert_eq!(bits(call(22, vec![sum()])), Some(33));
    assert_eq!(bits(call(22, vec![])), None);
}

/// `Math.min` and `Math.max` compare their operands, so each must be an int32:
/// `x + 1` may be 2^31, and the slot of an unsigned local holds other bits.
#[test]
fn a_selection_compares_int32_operands() {
    let mut tables = Tables::new();
    tables.i32_slots = HashMap::from([(1, "%a".into()), (2, "%b".into())]);
    let unsigned = HashSet::from([2]);
    let env = super::I32ChainEnv {
        unsigned_locals: &unsigned,
        ..tables.env()
    };
    let min = |a: Expr| i32_chain_magnitude_bits(&Expr::MathMin(vec![a, Expr::Integer(5)]), env);
    let binary = |op, right| Expr::Binary {
        byte_offset: 0,
        op,
        left: Box::new(x()),
        right: Box::new(Expr::Integer(right)),
    };
    assert_eq!(min(x()), Some(32));
    assert_eq!(min(binary(BinaryOp::BitOr, 0)), Some(32));
    assert_eq!(min(binary(BinaryOp::BitAnd, 255)), Some(8));
    assert_eq!(min(binary(BinaryOp::Add, 1)), None);
    assert_eq!(min(Expr::LocalGet(2)), None);
    assert_eq!(min(Expr::MathMax(vec![binary(BinaryOp::Add, 1)])), None);
}
