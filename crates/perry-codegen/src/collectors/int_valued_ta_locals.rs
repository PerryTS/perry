//! Flow analysis: locals safe to treat as native-i32 ("integer-valued") even
//! though (at least) one of their writes is a *possibly out-of-bounds* integer
//! typed-array element read or a runtime-guarded numeric-array element read.
//!
//! ## Motivation (bcryptjs `_encipher` Feistel accumulators)
//!
//! ```ignore
//! function _encipher(lr: any, off: number, P: Int32Array, S: Int32Array) {
//!   let l = lr[off], r = lr[off + 1];   // lr is guarded as number[] in the clone
//!   l ^= P[0];                          // only ever bitwise-updated
//!   ... S[l >>> 24] ... S[l & 0xff] ...  // only ever read in bitwise / index ctx
//!   lr[off + 1] = l;                    // exact i32 after the first ^= write
//! }
//! ```
//!
//! `l` / `r` are logically int32, but their declared type is erased to `Any`
//! (the `let l = lr[off]` inference does not propagate the element type). The
//! specialized entry proves `lr` is a numeric array at runtime, but the local
//! representation collector alone rejects an unbounded `lr[off]`, so `l` gets no i32
//! shadow slot and the Feistel loop repeatedly calls `js_number_coerce`.
//!
//! ## The soundness trap
//!
//! An integer typed-array or guarded numeric-array element read is numeric only
//! **in-bounds**. An OOB / negative / fractional index yields **`undefined`**
//! (a NaN-boxed value), NOT an integer.
//! (`Uint8ArrayGet` / `BufferIndexGet` have the same Number-or-`undefined`
//! contract as a general typed-array read.) So marking such a local i32
//! unconditionally would let `let x = S[oob]; console.log(x)` print a number
//! (`fptosi(undefined)` garbage / the seeded `0`) where JS prints `undefined`.
//!
//! ## What makes it sound
//!
//! A local is admitted here **only** when BOTH hold:
//!
//! 1. **Every write** produces an i32-representable value OR is an int-kind
//!    typed-array element read (`Int8/Uint8/Uint8Clamped/Int16/Uint16/Int32` —
//!    NOT `Uint32`, NOT the float / bigint kinds), or a numeric-array read
//!    backed by the specialized entry's runtime guard. An erasable source
//!    `number[]` annotation alone is never evidence. Other admitted writes are:
//!    a bitwise op (`& | ^ << >> >>>`) or `~` whose result is not a BigInt
//!    (#10418), `Math.imul`, an i32 literal,
//!    `undefined` (the hoisted-`var` seed — `ToInt32(undefined) == 0`, the
//!    slot's seed value), or a `Uint8ArrayGet`/`BufferIndexGet`. NOT `*`
//!    (a single product can exceed 2^53 and round). Additive `+`/`-` is
//!    admitted ONLY under the wrap-i32 extension (`additive_write_admissible`,
//!    representation-selection Phase 2): a STRAIGHT-LINE (never in-loop)
//!    Add/Sub tree over exact-i32 operands (in-bounds-PROVEN int-TA reads,
//!    literals, bitwise results, other candidates), where the slot carries the
//!    ToInt32 image of the true value — sound because rule (2) makes the image
//!    the only thing ever observed, and bounded straight-line chains keep the
//!    true f64 intermediates exactly representable.
//! 2. **Every observation** is in an integer-coercing context — the direct
//!    operand of a bitwise binary/unary op, or the value of an element store
//!    whose own value is discarded, into a receiver proven a typed array of a
//!    wrapping integer kind. The sole narrow
//!    exception is a guarded-array seed followed by a direct bitwise write in
//!    the function's root body, when every subsequent write also produces an
//!    exact i32. That dominating normalization licenses later bare reads.
//!    Otherwise, NEVER a context
//!    where `undefined`-vs-integer is distinguishable (array index, additive
//!    operand, `%`/`/`, comparison, call argument, `return`, `console.log`,
//!    `String()`, `typeof`, property/field/plain-array store, `+` string, …).
//!
//! "Typed array" is proven in both rules, never declared: by the
//! whole-program facts of the element site, or by construction (`Proofs`).
//!
//! Under (2) the local's runtime value is *always* fed through `ToInt32`
//! (`ToInt32(undefined) == 0`), and the i32 slot is seeded with the same `0`
//! for an OOB read (see the NaN-safe seed in `stmt/let_stmt.rs`), so the two
//! representations are byte-for-byte indistinguishable — while the fast i32
//! chain is unlocked. A root-level bitwise normalization similarly makes the
//! JavaScript value itself an exact i32; nested normalizations are deliberately
//! ignored because abrupt control flow could bypass them.
//!
//! ## Under-approximation
//!
//! This is deliberately conservative (the #6794 family rule: a correct 1.1×
//! beats an unsound 1.42×). It requires the local to be `let`-declared (params
//! excluded — their incoming argument is an unmodeled write), rejects `++`/`--`
//! targets, rejects any local referenced inside a closure body, and does NOT
//! chase copy chains (`m = l`). Anything unproven is simply left as f64.
//! Rule (1)'s strict arm is judged per write structurally; the wrap-i32
//! additive arm references other candidates, so admission and the rule-(2)
//! walk run to a (small, monotone-shrinking) fixpoint.
//!
//! Gated by `PERRY_INT_VALUED_LOCALS` (default on; `=0`/`off`/`false` disables
//! for A/B bisection — keyed into the object cache in `object_cache.rs`).

use std::collections::{HashMap, HashSet};

use perry_hir::types::Type as HirType;
use perry_hir::{BinaryOp, Expr, Param, Stmt, UnaryOp};

use super::not_bigint_locals::NotBigIntFacts;
use crate::expr::ta_element_read::element_offset_of;

/// `PERRY_INT_VALUED_LOCALS` gate. Enabled by default; `=0`/`off`/`false`
/// disables the analysis (returns an empty set), reverting the affected locals
/// to the f64 representation. Mirrors the sibling codegen fast-path env gates.
pub fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_INT_VALUED_LOCALS").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// Integer typed-array element kinds whose value round-trips through a signed
/// i32 slot AND whose OOB read (`undefined`) is `ToInt32`-equal to `0`.
/// Excludes `Uint32Array` (upper half does not fit a signed i32) and the
/// float / bigint kinds. Mirrors `i32_locals::typed_array_kind_elem_fits_i32`
/// but keyed on the class name.
fn is_int_elem_typed_array_class(name: &str) -> bool {
    matches!(
        name,
        "Int8Array"
            | "Uint8Array"
            | "Uint8ClampedArray"
            | "Int16Array"
            | "Uint16Array"
            | "Int32Array"
    )
}

/// True when `object` is a local/param whose declared type is an int-kind
/// typed array (so `object[i]` reads an integer-or-`undefined`, and
/// `object[i] = v` coerces `v` via `ToInt32`/`ToUint8`/…).
fn receiver_is_int_kind_ta(object: &Expr, types: &HashMap<u32, HirType>) -> bool {
    let Expr::LocalGet(id) = object else {
        return false;
    };
    matches!(types.get(id), Some(HirType::Named(name)) if is_int_elem_typed_array_class(name))
}

/// What this analysis may rely on about a receiver. A declared type is not
/// among it: `u: Int32Array` may be given an array of strings, an object with
/// a setter or a `Float64Array`, whose element reads and stores have no int32
/// image. The declaration selects a receiver; one of these proves it.
struct Proofs<'a> {
    /// Parameters a specialized entry admitted through the runtime's
    /// numeric-array test ([`receiver_is_guarded_number_array`]).
    guarded_number_arrays: &'a HashSet<u32>,
    /// Bindings that hold one typed-array kind by construction
    /// ([`constructed_kinds`]).
    kinds: HashMap<u32, u8>,
    /// The whole-program facts' kind of every receiver value of an element
    /// site ([`super::ModuleDispatchFacts::ta_site_kinds`]).
    sites: &'a std::collections::BTreeMap<u32, u8>,
}

impl Proofs<'_> {
    /// The typed-array kind every receiver value of the element access
    /// `object[..]` at `element_offset` is proven to have. (`null` and
    /// `undefined` may remain: the access throws on them.)
    fn kind(&self, object: &Expr, element_offset: u32) -> Option<u8> {
        self.sites.get(&element_offset).copied().or_else(|| {
            let Expr::LocalGet(id) = object else {
                return None;
            };
            self.kinds.get(id).copied()
        })
    }

    /// Is an element read there an int32 or `undefined`?
    fn reads_int32(&self, object: &Expr, element_offset: u32) -> bool {
        self.kind(object, element_offset)
            .and_then(super::pointer_locals::typed_array_class_name_for_kind)
            .is_some_and(is_int_elem_typed_array_class)
    }

    /// Does an element store there convert its value with ToInt8 .. ToUint32,
    /// each of which is a function of ToInt32 of the value? ToUint8Clamp is
    /// not one (2^32 - 1 clamps to 255, its int32 image -1 to 0), nor is a
    /// float or BigInt conversion.
    fn stores_to_int32(&self, object: &Expr, element_offset: u32) -> bool {
        self.kind(object, element_offset)
            .is_some_and(crate::expr::typed_element::wrapping_int_kind)
    }
}

/// The bindings that hold a typed array of one kind whenever they hold an
/// object, by construction: a specialized entry's `TaPtr` parameter the body
/// never rebinds, a module binding whose only write is such a construction,
/// and a local of this body whose every write constructs that kind.
fn constructed_kinds(
    stmts: &[Stmt],
    binding_types: &HashMap<u32, HirType>,
    spec_ta_params: &HashSet<u32>,
    module_global_proven_types: &HashMap<u32, HirType>,
    written_elsewhere: &HashSet<u32>,
) -> HashMap<u32, u8> {
    use crate::expr::typed_element::type_kind;
    let mut writes: HashMap<u32, Vec<Option<&Expr>>> = HashMap::new();
    let mut declared = HashSet::new();
    super::not_bigint_locals::collect_writes(stmts, &mut writes, &mut declared);
    let mut updated = HashSet::new();
    super::scalar_method_dispatch::for_each_expr_in_stmts(stmts, &mut |e| {
        if let Expr::Update { id, .. } = e {
            updated.insert(*id);
        }
    });
    let mut kinds: HashMap<u32, u8> = module_global_proven_types
        .iter()
        .filter_map(|(id, ty)| Some((*id, type_kind(ty)?)))
        .collect();
    // The entry's proof is the class its binding type was set to.
    kinds.extend(
        spec_ta_params
            .iter()
            .filter(|id| !writes.contains_key(id) && !updated.contains(id))
            .filter_map(|id| Some((*id, type_kind(binding_types.get(id)?)?))),
    );
    for (id, writes) in &writes {
        if !declared.contains(id) || written_elsewhere.contains(id) || updated.contains(id) {
            continue;
        }
        let mut constructions = writes
            .iter()
            .filter(|w| !matches!(w, None | Some(Expr::Undefined)))
            .map(|w| {
                let class = w.and_then(|e| crate::codegen::module_global_runtime_type(e, false))?;
                type_kind(&class)
            });
        if let Some(Some(kind)) = constructions.next() {
            if constructions.all(|k| k == Some(kind)) {
                kinds.insert(*id, kind);
            }
        }
    }
    kinds
}

/// A guarded `number[]` element read has the same property this analysis needs
/// from an integer typed-array read: its value is either a Number or
/// `undefined`, so its canonical i32 image is exactly `ToInt32(value)`.
///
/// Unlike typed arrays, a TypeScript `number[]` annotation is not runtime
/// evidence.  Only parameters in `Proofs::guarded_number_arrays` reached a
/// specialized entry through `js_param_type_guard`, which checks the array's
/// numeric-element descriptor before the body runs.
fn receiver_is_guarded_number_array(object: &Expr, proofs: &Proofs<'_>) -> bool {
    matches!(object, Expr::LocalGet(id) if proofs.guarded_number_arrays.contains(id))
}

fn is_i32_image_seed_read(e: &Expr, types: &HashMap<u32, HirType>, proofs: &Proofs<'_>) -> bool {
    matches!(e, Expr::IndexGet { object, .. } | Expr::RegionOut { object, .. }
        if (receiver_is_int_kind_ta(object, types)
            && proofs.reads_int32(object, element_offset_of(e)))
            || receiver_is_guarded_number_array(object, proofs))
}

/// #7700: `u8[k]` is a BYTE read — hence integer-valued — only when `k` is a
/// number at runtime. With a symbol or string key it reads a PROPERTY, and the
/// value is whatever that property holds (a method, a length, an expando).
fn uint8array_get_is_byte_read(index: &Expr, numeric_locals: &HashSet<u32>) -> bool {
    super::uint8array_get_reads_a_byte(index, &mut |id| numeric_locals.contains(&id))
}

/// Byte element reads have the same possibly-OOB `undefined` seed semantics
/// as the general integer typed-array reads above. Keep them out of the
/// unconditional integer-local proof and admit them only through this
/// analysis, whose observation walk proves that `undefined` and its i32 image
/// `0` cannot be distinguished.
///
/// The two nodes are spelled from the receiver's declared type, so the
/// receiver is proven here as any other.
fn is_byte_i32_image_seed_read(
    e: &Expr,
    numeric_locals: &HashSet<u32>,
    proofs: &Proofs<'_>,
) -> bool {
    match e {
        Expr::Uint8ArrayGet { array, index, .. } => {
            uint8array_get_is_byte_read(index, numeric_locals)
                && proofs.reads_int32(array, element_offset_of(e))
        }
        Expr::BufferIndexGet { buffer, .. } => proofs.reads_int32(buffer, element_offset_of(e)),
        _ => false,
    }
}

fn is_bitwise_binop(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr
            | BinaryOp::UShr
    )
}

/// Rule (1): a write whose value is *always* a genuine 32-bit integer, OR a
/// possibly-OOB int typed-array read (integer in-bounds, `undefined` OOB — made
/// observationally equivalent to `0` by rule (2)). Rejects additive / `*` /
/// `/` / `%` (i32 overflow / non-integer), copies, calls, and everything else.
fn write_is_i32_producing_safe(
    e: &Expr,
    types: &HashMap<u32, HirType>,
    proofs: &Proofs<'_>,
    numeric_locals: &HashSet<u32>,
) -> bool {
    match e {
        Expr::Integer(n) => super::i32_locals::integer_literal_fits_i32(*n),
        // Hoisted-`var` seed (`var n, l = lr[off]` lowers as `Let{l,
        // Undefined}` + `Let{l, lr[off]}`): `ToInt32(undefined) == 0`, which
        // is exactly the value the i32 slot is seeded with, and rule (2)
        // already guarantees every observation is ToInt32-coercing — so an
        // `undefined` write is indistinguishable from the 0 it becomes.
        Expr::Undefined => true,
        // Byte reads are integer in-bounds and `undefined` OOB. Rule (2)
        // makes the latter observationally equivalent to its i32 image `0`.
        // #7700: `Uint8ArrayGet` qualifies only with a numeric key.
        Expr::Uint8ArrayGet { .. } | Expr::BufferIndexGet { .. } => {
            is_byte_i32_image_seed_read(e, numeric_locals, proofs)
        }
        // Int-kind typed-array element read (possibly OOB → `undefined`).
        Expr::IndexGet { .. } | Expr::RegionOut { .. } => is_i32_image_seed_read(e, types, proofs),
        // Bitwise ops coerce both operands to int32 and yield int32 regardless
        // of operand shapes — no operand check needed.
        Expr::Binary { op, .. } => is_bitwise_binop(*op),
        Expr::Unary {
            op: UnaryOp::BitNot,
            ..
        } => true,
        Expr::MathImul(_, _) => true,
        _ => false,
    }
}

/// Rule (1) with the BigInt case excluded (#10418). `&` `|` `^` `<<` `>>` and
/// `~` compute a BigInt from BigInt operands, so such a write is an exact i32
/// only when `not_bigint` proves its result a Number or an operand is one — a
/// `pool` member or another rule-(1) value. Without this, `let x = u8[0]; x =
/// a & b` truncated the BigInt `a & b` into the i32 slot.
fn write_is_i32_number_safe(
    e: &Expr,
    types: &HashMap<u32, HirType>,
    proofs: &Proofs<'_>,
    numeric_locals: &HashSet<u32>,
    pool: &HashSet<u32>,
    not_bigint: &NotBigIntFacts,
) -> bool {
    if !write_is_i32_producing_safe(e, types, proofs, numeric_locals) {
        return false;
    }
    let operand_is_number = |operand: &Expr| {
        matches!(operand, Expr::LocalGet(id) if pool.contains(id))
            || write_is_i32_number_safe(operand, types, proofs, numeric_locals, pool, not_bigint)
    };
    match e {
        Expr::Binary { left, right, .. } => {
            not_bigint.bitwise_result_is_number(e)
                || operand_is_number(left)
                || operand_is_number(right)
        }
        Expr::Unary { operand, .. } => {
            not_bigint.bitwise_result_is_number(e) || operand_is_number(operand)
        }
        _ => true,
    }
}

/// True when the JavaScript value produced by a write is itself an exact i32,
/// not merely a value whose `ToInt32` image is safe to retain.  Once such a
/// write dominates a later read, non-coercing observations are safe too: the
/// canonical slot and the JavaScript value are then identical.
fn write_establishes_exact_i32(
    e: &Expr,
    types: &HashMap<u32, HirType>,
    ta_lens: &HashMap<u32, i64>,
    _numeric_locals: &HashSet<u32>,
) -> bool {
    match e {
        Expr::Integer(n) => super::i32_locals::integer_literal_fits_i32(*n),
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            receiver_is_int_kind_ta(object, types)
                && matches!(object.as_ref(), Expr::LocalGet(arr)
                if matches!(
                    (ta_lens.get(arr), super::integer_locals::static_index_window(index)),
                    (Some(len), Some((lo, hi))) if lo >= 0 && hi < *len
                ))
        }
        // `>>> 0` and a variable shift yield a u32 the signed slot cannot hold.
        Expr::Binary {
            op: BinaryOp::UShr,
            right,
            ..
        } => matches!(right.as_ref(), Expr::Integer(k) if k & 31 != 0),
        Expr::Binary { op, .. } if is_bitwise_binop(*op) => true,
        Expr::Unary {
            op: UnaryOp::BitNot,
            ..
        } => true,
        Expr::MathImul(_, _) => true,
        _ => false,
    }
}

/// One-pass structural facts gathered before eligibility is decided.
#[derive(Default)]
struct Facts<'a> {
    /// Every write (Let init + `LocalSet` rhs) per local, with a flag for
    /// "this write sits inside a loop" (additive writes must be straight-line
    /// — see the wrap-i32 extension below).
    writes: HashMap<u32, Vec<(&'a Expr, bool)>>,
    /// Locals introduced by a `Stmt::Let` (candidates must be `let`-declared —
    /// params carry an unmodeled incoming-argument write).
    let_declared: HashSet<u32>,
    /// Locals with ≥1 int-kind typed-array or guarded numeric-array element
    /// read write (the seed: only these need this analysis; a local with no
    /// such write is already handled by `collect_integer_locals` when it
    /// qualifies).
    seeded: HashSet<u32>,
    /// Targets of `++`/`--` — excluded (the update's `± 1` can overflow i32 and
    /// is not modeled as a write here).
    update_targets: HashSet<u32>,
    /// Locals referenced (read or written) anywhere inside a closure body —
    /// excluded (a captured local cannot use the i32 slot).
    closure_refs: HashSet<u32>,
}

/// Wrap-i32 extension (representation-selection Phase 2): a write that is an
/// `Add`/`Sub` tree over EXACT-i32 operands. `ToInt32(a + b) ==
/// wrap32(ToInt32(a) + ToInt32(b))` whenever the true f64 intermediates stay
/// exactly representable, so a local whose every observation is
/// ToInt32-coercing may carry the WRAPPED image of an additive chain — the
/// bcryptjs `n += S[...]` Feistel accumulator. Soundness needs three extra
/// legs, all enforced by the caller:
/// - operands must be undefined-free EXACT int32 values — an in-bounds-PROVEN
///   int-TA read (static window < known constant length), an i32 literal, a
///   bitwise/`~`/`Math.imul` result, or another wrap-i32/strict
///   candidate (whose slot holds the ToInt32 image by induction);
/// - the additive write must be STRAIGHT-LINE (not inside any loop): a
///   loop-carried additive chain grows the true float unboundedly until f64
///   addition rounds (≥ 2^53) and the wrapped image diverges. Straight-line
///   chains are bounded by the body's statement count (≪ 2^20 additions), so
///   every true intermediate stays < 2^52 — exact;
/// - candidate reads at additive-operand positions are blessed by the
///   observation walk (`observe_additive_rhs`), everything else keeps the
///   strict coercing rule (in particular an INDEX position is still
///   disqualifying — a wrapped image used as an index could alias a
///   different element than the true out-of-range value).
fn additive_write_admissible(
    e: &Expr,
    types: &HashMap<u32, HirType>,
    ta_lens: &HashMap<u32, i64>,
    pool: &HashSet<u32>,
    numeric_locals: &HashSet<u32>,
    not_bigint: &NotBigIntFacts,
) -> bool {
    let admissible = |sub: &Expr| {
        additive_write_admissible(sub, types, ta_lens, pool, numeric_locals, not_bigint)
    };
    match e {
        Expr::Integer(n) => super::i32_locals::integer_literal_fits_i32(*n),
        Expr::LocalGet(id) => pool.contains(id),
        // In-bounds-proven int-kind typed-array read: never `undefined`.
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            receiver_is_int_kind_ta(object, types)
                && matches!(object.as_ref(), Expr::LocalGet(arr)
                if matches!(
                    (ta_lens.get(arr), super::integer_locals::static_index_window(index)),
                    (Some(len), Some((lo, hi))) if lo >= 0 && hi < *len
                ))
        }
        // Exact ToInt32/ToUint32 producers once the result is not a BigInt
        // (#10418): proven by `not_bigint` or by an admissible operand.
        Expr::Binary {
            op, left, right, ..
        } if is_bitwise_binop(*op) => {
            not_bigint.bitwise_result_is_number(e) || admissible(left) || admissible(right)
        }
        Expr::Unary {
            op: UnaryOp::BitNot,
            operand,
        } => not_bigint.bitwise_result_is_number(e) || admissible(operand),
        Expr::MathImul(_, _) => true,
        Expr::Binary {
            op, left, right, ..
        } if matches!(op, BinaryOp::Add | BinaryOp::Sub) => admissible(left) && admissible(right),
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Wrap-i32 flow leg: additive operands must be provably NUMBER-valued at the
// write site. Pool membership alone is NOT enough — a pool member seeded by a
// possibly-OOB int-TA read keeps the invariant `image == ToInt32(true)` (true
// `undefined` → image 0), but that invariant does not survive an ADDITIVE
// step: JS computes `undefined + 1 == NaN` (→ every later ToInt32 is 0) while
// the image path computes `wrap(0 + 1) == 1`. So an additive `LocalGet`
// operand is only admissible when, at that program point, every path since
// the local's last write established a genuine Number (never `undefined`).
// ---------------------------------------------------------------------------

/// Does this RHS provably leave a NUMBER (never `undefined`) in the target?
/// `numberish` is the flow set at the write site (for `LocalGet` copies and
/// additive sub-trees).
pub(super) fn write_establishes_number(
    e: &Expr,
    types: &HashMap<u32, HirType>,
    ta_lens: &HashMap<u32, i64>,
    numberish: &HashSet<u32>,
    numeric_locals: &HashSet<u32>,
) -> bool {
    match e {
        Expr::Integer(_) | Expr::Number(_) => true,
        // Bitwise / `~` / `Math.imul` are number-or-throw (a throw means the
        // write never completes).
        Expr::Binary { op, .. } if is_bitwise_binop(*op) => true,
        Expr::Unary {
            op: UnaryOp::BitNot,
            ..
        } => true,
        Expr::MathImul(_, _) => true,
        // In-bounds-PROVEN int-kind typed-array read: never `undefined`.
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            receiver_is_int_kind_ta(object, types)
                && matches!(object.as_ref(), Expr::LocalGet(arr)
                if matches!(
                    (ta_lens.get(arr), super::integer_locals::static_index_window(index)),
                    (Some(len), Some((lo, hi))) if lo >= 0 && hi < *len
                ))
        }
        Expr::LocalGet(id) => numberish.contains(id),
        Expr::Binary {
            op, left, right, ..
        } if matches!(op, BinaryOp::Add | BinaryOp::Sub) => {
            write_establishes_number(left, types, ta_lens, numberish, numeric_locals)
                && write_establishes_number(right, types, ta_lens, numberish, numeric_locals)
        }
        _ => false,
    }
}

/// `LocalGet` leaves on the Add/Sub SPINE of an additive write (the positions
/// whose true value feeds a float add). Leaves inside bitwise sub-trees or
/// index expressions are NOT spine leaves — a bitwise sub-result is a number
/// regardless of what it coerced.
fn additive_spine_locals_numberish(e: &Expr, numberish: &HashSet<u32>) -> bool {
    match e {
        Expr::LocalGet(id) => numberish.contains(id),
        Expr::Binary {
            op, left, right, ..
        } if matches!(op, BinaryOp::Add | BinaryOp::Sub) => {
            additive_spine_locals_numberish(left, numberish)
                && additive_spine_locals_numberish(right, numberish)
        }
        // Every other admissible leaf (in-bounds read, literal, bitwise,
        // imul, byte read) is a number by construction.
        _ => true,
    }
}

/// One flow walk over the whole body: maintains the `numberish` set and flags
/// every target of an additive-SHAPED write whose spine `LocalGet` operands
/// were not all provably numbers at that point. Control-flow meets are plain
/// intersections (claiming *less* numberish is always sound); a statement
/// carrying multiple writes to one target only keeps it numberish when every
/// such write establishes a number (robust to sub-expression evaluation
/// order).
fn additive_flow_invalid_targets(
    stmts: &[Stmt],
    types: &HashMap<u32, HirType>,
    ta_lens: &HashMap<u32, i64>,
    numeric_locals: &HashSet<u32>,
) -> HashSet<u32> {
    let mut invalid = HashSet::new();
    let mut numberish = HashSet::new();
    additive_flow_stmts(
        stmts,
        types,
        ta_lens,
        numeric_locals,
        &mut numberish,
        &mut invalid,
    );
    invalid
}

fn additive_flow_stmts(
    stmts: &[Stmt],
    types: &HashMap<u32, HirType>,
    ta_lens: &HashMap<u32, i64>,
    numeric_locals: &HashSet<u32>,
    numberish: &mut HashSet<u32>,
    invalid: &mut HashSet<u32>,
) {
    for s in stmts {
        additive_flow_stmt(s, types, ta_lens, numeric_locals, numberish, invalid);
    }
}

fn additive_flow_stmt(
    s: &Stmt,
    types: &HashMap<u32, HirType>,
    ta_lens: &HashMap<u32, i64>,
    numeric_locals: &HashSet<u32>,
    numberish: &mut HashSet<u32>,
    invalid: &mut HashSet<u32>,
) {
    match s {
        Stmt::Let { id, init, .. } => match init {
            Some(e) => {
                additive_flow_expr_write(*id, e, types, ta_lens, numeric_locals, numberish, invalid)
            }
            // `let x;` — undefined.
            None => {
                numberish.remove(id);
            }
        },
        Stmt::Expr(e) | Stmt::Throw(e) => {
            additive_flow_expr(e, types, ta_lens, numeric_locals, numberish, invalid)
        }
        Stmt::Return(Some(e), _) => {
            additive_flow_expr(e, types, ta_lens, numeric_locals, numberish, invalid)
        }
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            additive_flow_expr(
                condition,
                types,
                ta_lens,
                numeric_locals,
                numberish,
                invalid,
            );
            let mut then_set = numberish.clone();
            additive_flow_stmts(
                then_branch,
                types,
                ta_lens,
                numeric_locals,
                &mut then_set,
                invalid,
            );
            let mut else_set = numberish.clone();
            if let Some(eb) = else_branch {
                additive_flow_stmts(eb, types, ta_lens, numeric_locals, &mut else_set, invalid);
            }
            *numberish = then_set.intersection(&else_set).copied().collect();
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            // Zero-or-more (resp. one-or-more) executions: meet the pre-state
            // with the post-body state. Walking the body with the PRE-state is
            // conservative for later iterations too, since the walk can only
            // remove entries the body would remove on any iteration.
            let mut body_set = numberish.clone();
            additive_flow_expr(
                condition,
                types,
                ta_lens,
                numeric_locals,
                &mut body_set,
                invalid,
            );
            additive_flow_stmts(body, types, ta_lens, numeric_locals, &mut body_set, invalid);
            numberish.retain(|id| body_set.contains(id));
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(i) = init {
                additive_flow_stmt(i, types, ta_lens, numeric_locals, numberish, invalid);
            }
            let mut body_set = numberish.clone();
            if let Some(c) = condition {
                additive_flow_expr(c, types, ta_lens, numeric_locals, &mut body_set, invalid);
            }
            if let Some(u) = update {
                additive_flow_expr(u, types, ta_lens, numeric_locals, &mut body_set, invalid);
            }
            additive_flow_stmts(body, types, ta_lens, numeric_locals, &mut body_set, invalid);
            numberish.retain(|id| body_set.contains(id));
        }
        Stmt::Labeled { body, .. } => {
            additive_flow_stmt(body, types, ta_lens, numeric_locals, numberish, invalid)
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            // The try body may partially execute; the catch entry state is
            // unknown. Meet everything.
            let mut body_set = numberish.clone();
            additive_flow_stmts(body, types, ta_lens, numeric_locals, &mut body_set, invalid);
            numberish.retain(|id| body_set.contains(id));
            if let Some(c) = catch {
                let mut catch_set = numberish.clone();
                additive_flow_stmts(
                    &c.body,
                    types,
                    ta_lens,
                    numeric_locals,
                    &mut catch_set,
                    invalid,
                );
                numberish.retain(|id| catch_set.contains(id));
            }
            if let Some(f) = finally {
                let mut fin_set = numberish.clone();
                additive_flow_stmts(f, types, ta_lens, numeric_locals, &mut fin_set, invalid);
                numberish.retain(|id| fin_set.contains(id));
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            additive_flow_expr(
                discriminant,
                types,
                ta_lens,
                numeric_locals,
                numberish,
                invalid,
            );
            let pre = numberish.clone();
            for case in cases {
                if let Some(t) = &case.test {
                    additive_flow_expr(t, types, ta_lens, numeric_locals, numberish, invalid);
                }
                let mut case_set = pre.clone();
                additive_flow_stmts(
                    &case.body,
                    types,
                    ta_lens,
                    numeric_locals,
                    &mut case_set,
                    invalid,
                );
                numberish.retain(|id| case_set.contains(id));
            }
        }
        Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::Return(None, _)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => {}
    }
}

/// Process one WRITE (Let init or LocalSet rhs): validate an additive-shaped
/// RHS's spine operands against the current `numberish` set, then update the
/// target's numberish status from the RHS.
fn additive_flow_expr_write(
    target: u32,
    rhs: &Expr,
    types: &HashMap<u32, HirType>,
    ta_lens: &HashMap<u32, i64>,
    numeric_locals: &HashSet<u32>,
    numberish: &mut HashSet<u32>,
    invalid: &mut HashSet<u32>,
) {
    // Walk nested writes inside the RHS first (their effects precede the
    // outer store; any imprecision here only removes numberish entries).
    additive_flow_expr(rhs, types, ta_lens, numeric_locals, numberish, invalid);
    if matches!(rhs, Expr::Binary { op, .. } if matches!(op, BinaryOp::Add | BinaryOp::Sub))
        && !additive_spine_locals_numberish(rhs, numberish)
    {
        invalid.insert(target);
    }
    if write_establishes_number(rhs, types, ta_lens, numberish, numeric_locals) {
        numberish.insert(target);
    } else {
        numberish.remove(&target);
    }
}

fn additive_flow_expr(
    e: &Expr,
    types: &HashMap<u32, HirType>,
    ta_lens: &HashMap<u32, i64>,
    numeric_locals: &HashSet<u32>,
    numberish: &mut HashSet<u32>,
    invalid: &mut HashSet<u32>,
) {
    match e {
        Expr::LocalSet(id, rhs) => {
            additive_flow_expr_write(*id, rhs, types, ta_lens, numeric_locals, numberish, invalid);
        }
        // `x++` may produce a BigInt (ToNumeric preserves kind) — drop.
        Expr::Update { id, .. } => {
            numberish.remove(id);
        }
        // A closure body can run at any time and write anything — drop every
        // local it references (candidates referencing closures are excluded
        // anyway; this keeps NON-candidate operand bookkeeping honest).
        Expr::Closure { .. } => {
            let mut refs = HashSet::new();
            collect_closure_refs(e, &mut refs);
            numberish.retain(|id| !refs.contains(id));
        }
        _ => {
            perry_hir::walker::walk_expr_children(e, &mut |c| {
                additive_flow_expr(c, types, ta_lens, numeric_locals, numberish, invalid)
            });
        }
    }
}

pub fn collect_int_valued_ta_locals(
    stmts: &[Stmt],
    params: &[Param],
    binding_types: &HashMap<u32, HirType>,
    extra_ta_lens: &HashMap<u32, i64>,
    guarded_number_arrays: &HashSet<u32>,
    numeric_store_keys: &std::collections::BTreeSet<u32>,
    // What proves a typed-array receiver ([`Proofs`]).
    spec_ta_params: &HashSet<u32>,
    module_global_proven_types: &HashMap<u32, HirType>,
    written_elsewhere: &HashSet<u32>,
    ta_site_kinds: &std::collections::BTreeMap<u32, u8>,
    // #10418: which bitwise writes are Numbers rather than possible BigInts.
    not_bigint: &NotBigIntFacts,
) -> HashSet<u32> {
    // Declared-type map (params + let bindings), used to classify typed-array
    // receivers. Params are included so `lr: Int32Array` resolves.
    let mut types: HashMap<u32, HirType> = binding_types.clone();
    for p in params {
        types.entry(p.id).or_insert_with(|| p.ty.clone());
    }
    let proofs = &Proofs {
        guarded_number_arrays,
        kinds: constructed_kinds(
            stmts,
            binding_types,
            spec_ta_params,
            module_global_proven_types,
            written_elsewhere,
        ),
        sites: ta_site_kinds,
    };
    // Constant typed-array lengths for the wrap-i32 in-bounds proof: in-body
    // literal-length const views plus caller-supplied lengths (spec-ABI
    // `TaPtr` params carry theirs from the call-site pre-pass).
    // #7700: which locals hold a number, so `u8[k]` keyed on one is a byte
    // read. `binding_types` covers params and module globals only, so the body
    // `let`s — above all the counter in `for (let i = …) sum += buf[i]` — have
    // to be walked for, or the hottest buffer shape loses its i32 slot.
    let numeric_locals = super::collect_numeric_typed_locals(stmts, params, binding_types);
    let mut ta_lens = super::integer_locals::collect_const_int_ta_views(stmts);
    for (id, len) in extra_ta_lens {
        ta_lens.entry(*id).or_insert(*len);
    }

    let mut facts = Facts::default();
    collect_facts(stmts, &types, proofs, false, &mut facts);
    // The ordinary integer-local proof cannot admit byte reads because their
    // value is `undefined` out of bounds. Seed them here instead, beside the
    // general int-typed-array reads, so coercing-only users retain the i32
    // optimization while bare consumers preserve the boxed value.
    facts
        .seeded
        .extend(facts.writes.iter().filter_map(|(id, writes)| {
            writes
                .iter()
                .any(|(write, _)| is_byte_i32_image_seed_read(write, &numeric_locals, proofs))
                .then_some(*id)
        }));
    // Flow leg of the wrap-i32 additive extension: targets of additive-shaped
    // writes whose spine operands were not provably NUMBERS at the write site
    // (an `undefined`-able operand breaks `image == ToInt32(true)` through a
    // float add — `undefined + 1` is NaN→0, the image path would say 1).
    let additive_invalid = additive_flow_invalid_targets(stmts, &types, &ta_lens, &numeric_locals);
    // #9363: locals a loop body re-seeds unconditionally every iteration, which
    // bounds an in-loop additive chain to one body's worth. See
    // `collect_loop_reseeded_locals` for why no dominance argument is needed.
    let loop_reseeded = {
        let mut out = HashSet::new();
        collect_loop_reseeded_locals(stmts, &types, proofs, false, &mut out);
        out
    };

    // Rule (1) admission. A candidate is a `let`-declared local with ≥1
    // int-TA-read write, whose EVERY write is i32-producing-safe (or, in the
    // wrap-i32 extension, a straight-line additive tree over exact operands),
    // that is not a `++`/`--` target and not referenced in a closure.
    // Additive operands may reference OTHER candidates, so admission runs to a
    // fixpoint from an optimistic pool.
    let base_ok = |id: u32, facts: &Facts<'_>| {
        facts.let_declared.contains(&id)
            && facts.seeded.contains(&id)
            && !facts.update_targets.contains(&id)
            && !facts.closure_refs.contains(&id)
    };
    let mut pool: HashSet<u32> = facts
        .writes
        .keys()
        .copied()
        .filter(|id| base_ok(*id, &facts))
        .collect();
    loop {
        let before = pool.len();
        let snapshot = pool.clone();
        pool.retain(|id| {
            facts.writes[id].iter().all(|(w, in_loop)| {
                write_is_i32_number_safe(w, &types, proofs, &numeric_locals, &snapshot, not_bigint)
                    || ((!in_loop || loop_reseeded.contains(id))
                        && !additive_invalid.contains(id)
                        && additive_write_admissible(
                            w,
                            &types,
                            &ta_lens,
                            &snapshot,
                            &numeric_locals,
                            not_bigint,
                        ))
            })
        });
        if pool.len() == before {
            break;
        }
    }
    let mut candidates = pool;
    if candidates.is_empty() {
        return candidates;
    }

    // Rule (2) observation check: disqualify any candidate read in a
    // non-`ToInt32`-coercing position (additive-operand positions inside a
    // candidate's own admissible additive write are blessed). Disqualifying a
    // candidate can invalidate another candidate's additive operand, so this
    // also runs to a fixpoint.
    loop {
        let mut disqualified: HashSet<u32> = HashSet::new();
        let exact_after_root_normalization: HashSet<u32> = candidates
            .iter()
            .copied()
            .filter(|id| {
                let writes = &facts.writes[id];
                let Some((seed, _)) = writes.first() else {
                    return false;
                };
                let (Expr::IndexGet { object, .. } | Expr::RegionOut { object, .. }) = seed else {
                    return false;
                };
                // The seed may be undefined. Once a dominating bitwise
                // write normalizes it, even an ordinary property sees the
                // exact value. All subsequent writes must stay exact.
                (receiver_is_guarded_number_array(object, proofs)
                    || receiver_is_int_kind_ta(object, &types))
                    && !writes[1..].is_empty()
                    && writes[1..].iter().all(|(write, _)| {
                        write_establishes_exact_i32(write, &types, &ta_lens, &numeric_locals)
                    })
            })
            .collect();
        let additive_ctx = AdditiveCtx {
            proofs,
            numeric_store_keys,
            ta_lens: &ta_lens,
            pool: &candidates,
            exact_after_root_normalization: &exact_after_root_normalization,
            numeric_locals: &numeric_locals,
            not_bigint,
        };
        let mut exact_i32 = HashSet::new();
        observe_stmts(
            stmts,
            &candidates,
            &types,
            &additive_ctx,
            &mut exact_i32,
            &mut disqualified,
            true,
        );
        if disqualified.is_empty() {
            break;
        }
        candidates.retain(|id| !disqualified.contains(id));
        // A shrunken pool can turn a previously-admissible additive write
        // inadmissible — re-run rule (1) against the new pool.
        let mut changed = true;
        while changed {
            let before = candidates.len();
            let snapshot = candidates.clone();
            candidates.retain(|id| {
                facts.writes[id].iter().all(|(w, in_loop)| {
                    write_is_i32_number_safe(
                        w,
                        &types,
                        proofs,
                        &numeric_locals,
                        &snapshot,
                        not_bigint,
                    ) || (!in_loop
                        && !additive_invalid.contains(id)
                        && additive_write_admissible(
                            w,
                            &types,
                            &ta_lens,
                            &snapshot,
                            &numeric_locals,
                            not_bigint,
                        ))
                })
            });
            changed = candidates.len() != before;
        }
        if candidates.is_empty() {
            return candidates;
        }
    }
    candidates
}

/// Context for the additive-operand blessing in the observation walk.
struct AdditiveCtx<'a> {
    /// What proves a store's receiver.
    proofs: &'a Proofs<'a>,
    numeric_store_keys: &'a std::collections::BTreeSet<u32>,
    ta_lens: &'a HashMap<u32, i64>,
    pool: &'a HashSet<u32>,
    /// Guarded-array candidates whose first write is the possibly-undefined
    /// seed and whose remaining writes all produce an exact i32.  Only these
    /// may become observably exact after a direct, top-level normalization.
    exact_after_root_normalization: &'a HashSet<u32>,
    /// #7700: locals whose declared type says they hold a number.
    numeric_locals: &'a HashSet<u32>,
    /// #10418: see `additive_write_admissible`.
    not_bigint: &'a NotBigIntFacts,
}

// ---------------------------------------------------------------------------
// Fact collection (writes / seeds / update targets / closure refs).
// ---------------------------------------------------------------------------

fn collect_facts<'a>(
    stmts: &'a [Stmt],
    types: &HashMap<u32, HirType>,
    proofs: &Proofs<'_>,
    in_loop: bool,
    facts: &mut Facts<'a>,
) {
    for s in stmts {
        match s {
            Stmt::Let { id, init, .. } => {
                facts.let_declared.insert(*id);
                if let Some(e) = init {
                    record_write(*id, e, types, proofs, in_loop, facts);
                    collect_facts_expr(e, types, proofs, in_loop, facts);
                }
            }
            Stmt::Expr(e) | Stmt::Throw(e) => collect_facts_expr(e, types, proofs, in_loop, facts),
            Stmt::Return(opt, _) => {
                if let Some(e) = opt {
                    collect_facts_expr(e, types, proofs, in_loop, facts);
                }
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                collect_facts_expr(condition, types, proofs, in_loop, facts);
                collect_facts(then_branch, types, proofs, in_loop, facts);
                if let Some(eb) = else_branch {
                    collect_facts(eb, types, proofs, in_loop, facts);
                }
            }
            Stmt::While { condition, body } => {
                collect_facts_expr(condition, types, proofs, true, facts);
                collect_facts(body, types, proofs, true, facts);
            }
            Stmt::DoWhile { body, condition } => {
                collect_facts(body, types, proofs, true, facts);
                collect_facts_expr(condition, types, proofs, true, facts);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    collect_facts(
                        std::slice::from_ref(i.as_ref()),
                        types,
                        proofs,
                        in_loop,
                        facts,
                    );
                }
                if let Some(c) = condition {
                    collect_facts_expr(c, types, proofs, true, facts);
                }
                if let Some(u) = update {
                    collect_facts_expr(u, types, proofs, true, facts);
                }
                collect_facts(body, types, proofs, true, facts);
            }
            Stmt::Labeled { body, .. } => {
                collect_facts(
                    std::slice::from_ref(body.as_ref()),
                    types,
                    proofs,
                    in_loop,
                    facts,
                );
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                collect_facts(body, types, proofs, in_loop, facts);
                if let Some(c) = catch {
                    collect_facts(&c.body, types, proofs, in_loop, facts);
                }
                if let Some(f) = finally {
                    collect_facts(f, types, proofs, in_loop, facts);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                collect_facts_expr(discriminant, types, proofs, in_loop, facts);
                for case in cases {
                    if let Some(t) = &case.test {
                        collect_facts_expr(t, types, proofs, in_loop, facts);
                    }
                    collect_facts(&case.body, types, proofs, in_loop, facts);
                }
            }
            Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_)
            | Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_)
            | Stmt::ReleaseBoxes(_) => {}
        }
    }
}

/// Locals that a loop body RE-SEEDS on every iteration with a non-additive,
/// i32-producing write (#9363/#6898 follow-up).
///
/// The wrap-i32 additive arm is otherwise restricted to straight-line trees
/// because an in-loop chain can carry the true f64 value past 2^53, where it
/// rounds while the i32 slot wraps — and rule (2) only guarantees the ToInt32
/// image is observed, so the two would then disagree.
///
/// A re-seed removes exactly that hazard, and does so WITHOUT needing a
/// dominance argument: if a loop body unconditionally assigns the local a
/// fresh exact-i32 value on every iteration, then whatever additive writes the
/// same body performs, the local's magnitude never exceeds one body's worth of
/// them — the order of the re-seed within the body does not matter, because
/// the chain restarts once per iteration either way. With every addend below
/// 2^31, the true value stays under `(writes_per_body + 1) * 2^31`, and a body
/// would need ~4M additive writes to reach 2^53.
///
/// This is why the scan is deliberately narrow: the re-seed must sit at the
/// loop body's TOP level. A re-seed nested in an `if`/`switch`/`try` may not
/// run on a given iteration, which is precisely the case where the chain can
/// keep growing. Nested loops are scanned as their own bodies, so an inner
/// loop is judged by its own re-seeds, never by the outer body's.
///
/// The motivating shape is bcryptjs `_encipher`, this module's own subject:
/// `n = S[l >>> 24]` re-seeds every round, followed by at most two `+=` before
/// a bitwise write, so `|n| < 2^33`.
fn collect_loop_reseeded_locals<'a>(
    stmts: &'a [Stmt],
    types: &HashMap<u32, HirType>,
    proofs: &Proofs<'_>,
    inside_loop: bool,
    out: &mut HashSet<u32>,
) {
    for stmt in stmts {
        // Only a TOP-LEVEL `x = <rhs>` in a loop body counts as a re-seed.
        if inside_loop {
            if let Stmt::Expr(Expr::LocalSet(id, rhs)) = stmt {
                if write_is_i32_producing_safe(rhs, types, proofs, &HashSet::new()) {
                    out.insert(*id);
                }
            }
        }
        match stmt {
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => {
                collect_loop_reseeded_locals(body, types, proofs, true, out);
            }
            Stmt::For { body, init, .. } => {
                if let Some(init) = init.as_deref() {
                    collect_loop_reseeded_locals(
                        std::slice::from_ref(init),
                        types,
                        proofs,
                        inside_loop,
                        out,
                    );
                }
                collect_loop_reseeded_locals(body, types, proofs, true, out);
            }
            // Conditional and unwinding scaffolding: walk for NESTED loops, but
            // nothing directly inside them is an unconditional re-seed of the
            // enclosing body, so the flag is cleared.
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                collect_loop_reseeded_locals(then_branch, types, proofs, false, out);
                if let Some(eb) = else_branch {
                    collect_loop_reseeded_locals(eb, types, proofs, false, out);
                }
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                collect_loop_reseeded_locals(body, types, proofs, false, out);
                if let Some(c) = catch {
                    collect_loop_reseeded_locals(&c.body, types, proofs, false, out);
                }
                if let Some(f) = finally {
                    collect_loop_reseeded_locals(f, types, proofs, false, out);
                }
            }
            Stmt::Labeled { body, .. } => {
                collect_loop_reseeded_locals(
                    std::slice::from_ref(body),
                    types,
                    proofs,
                    inside_loop,
                    out,
                );
            }
            _ => {}
        }
    }
}

fn record_write<'a>(
    id: u32,
    rhs: &'a Expr,
    types: &HashMap<u32, HirType>,
    proofs: &Proofs<'_>,
    in_loop: bool,
    facts: &mut Facts<'a>,
) {
    facts.writes.entry(id).or_default().push((rhs, in_loop));
    if is_i32_image_seed_read(rhs, types, proofs) {
        facts.seeded.insert(id);
    }
}

fn collect_facts_expr<'a>(
    e: &'a Expr,
    types: &HashMap<u32, HirType>,
    proofs: &Proofs<'_>,
    in_loop: bool,
    facts: &mut Facts<'a>,
) {
    match e {
        Expr::LocalSet(id, rhs) => {
            record_write(*id, rhs, types, proofs, in_loop, facts);
        }
        Expr::Update { id, .. } => {
            facts.update_targets.insert(*id);
        }
        Expr::Closure { .. } => {
            // Everything a closure touches is excluded from candidacy.
            collect_closure_refs(e, &mut facts.closure_refs);
            // Still descend to record nested `Update` targets on ENCLOSING
            // locals (defensive; those ids are already in `closure_refs`).
            perry_hir::walker::walk_expr_children(e, &mut |c| {
                collect_facts_expr(c, types, proofs, in_loop, facts)
            });
            return;
        }
        _ => {}
    }
    perry_hir::walker::walk_expr_children(e, &mut |c| {
        collect_facts_expr(c, types, proofs, in_loop, facts)
    });
}

/// Collect every local id read or written anywhere inside `e` (used to exclude
/// closure-touched candidates). Walks closure bodies (statements) too.
fn collect_closure_refs(e: &Expr, out: &mut HashSet<u32>) {
    match e {
        Expr::LocalGet(id) | Expr::Update { id, .. } => {
            out.insert(*id);
        }
        Expr::LocalSet(id, value) => {
            out.insert(*id);
            collect_closure_refs(value, out);
        }
        Expr::Closure { body, .. } => {
            for s in body {
                collect_closure_refs_stmt(s, out);
            }
            perry_hir::walker::walk_expr_children(e, &mut |c| collect_closure_refs(c, out));
        }
        _ => {
            perry_hir::walker::walk_expr_children(e, &mut |c| collect_closure_refs(c, out));
        }
    }
}

fn collect_closure_refs_stmt(s: &Stmt, out: &mut HashSet<u32>) {
    match s {
        Stmt::Let { id, init, .. } => {
            out.insert(*id);
            if let Some(e) = init {
                collect_closure_refs(e, out);
            }
        }
        Stmt::Expr(e) | Stmt::Throw(e) => collect_closure_refs(e, out),
        Stmt::Return(opt, _) => {
            if let Some(e) = opt {
                collect_closure_refs(e, out);
            }
        }
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_closure_refs(condition, out);
            for s in then_branch {
                collect_closure_refs_stmt(s, out);
            }
            if let Some(eb) = else_branch {
                for s in eb {
                    collect_closure_refs_stmt(s, out);
                }
            }
        }
        Stmt::While { condition, body } => {
            collect_closure_refs(condition, out);
            for s in body {
                collect_closure_refs_stmt(s, out);
            }
        }
        Stmt::DoWhile { body, condition } => {
            for s in body {
                collect_closure_refs_stmt(s, out);
            }
            collect_closure_refs(condition, out);
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(i) = init {
                collect_closure_refs_stmt(i, out);
            }
            if let Some(c) = condition {
                collect_closure_refs(c, out);
            }
            if let Some(u) = update {
                collect_closure_refs(u, out);
            }
            for s in body {
                collect_closure_refs_stmt(s, out);
            }
        }
        Stmt::Labeled { body, .. } => collect_closure_refs_stmt(body, out),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            for s in body {
                collect_closure_refs_stmt(s, out);
            }
            if let Some(c) = catch {
                for s in &c.body {
                    collect_closure_refs_stmt(s, out);
                }
            }
            if let Some(f) = finally {
                for s in f {
                    collect_closure_refs_stmt(s, out);
                }
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            collect_closure_refs(discriminant, out);
            for case in cases {
                if let Some(t) = &case.test {
                    collect_closure_refs(t, out);
                }
                for s in &case.body {
                    collect_closure_refs_stmt(s, out);
                }
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Rule (2): observation check. `coercing` = whether a bare `LocalGet(cand)` in
// THIS position is fed through `ToInt32` (so an OOB `undefined` reads as `0`).
// ---------------------------------------------------------------------------

fn numeric_store(e: &Expr, key: &Expr, ctx: &AdditiveCtx<'_>) -> bool {
    super::index_uses::numeric_store(e, key, ctx.numeric_store_keys)
}

fn observe_stmts(
    stmts: &[Stmt],
    cands: &HashSet<u32>,
    types: &HashMap<u32, HirType>,
    additive: &AdditiveCtx<'_>,
    exact_i32: &mut HashSet<u32>,
    disq: &mut HashSet<u32>,
    root_body: bool,
) {
    for s in stmts {
        match s {
            Stmt::Let { id, init, .. } => {
                if let Some(e) = init {
                    // Same additive blessing as the `LocalSet` arm — a
                    // candidate's Let-init may be an admissible additive tree.
                    if cands.contains(id)
                        && additive_write_admissible(
                            e,
                            types,
                            additive.ta_lens,
                            additive.pool,
                            additive.numeric_locals,
                            additive.not_bigint,
                        )
                    {
                        observe_additive_rhs(e, cands, types, additive, exact_i32, disq);
                    } else {
                        observe(e, false, cands, types, additive, exact_i32, disq);
                    }
                }
            }
            Stmt::Expr(e) => {
                observe_discarded(e, cands, types, additive, exact_i32, disq);
                // Deliberately narrow dominance proof for indexed
                // seeds.  A direct statement in the function's root body
                // executes before every later statement.  Nested writes do
                // not establish this fact: break/continue/throw could bypass
                // them.  The precomputed set guarantees every write after
                // the seed is exact, so the fact cannot subsequently be lost.
                if root_body {
                    if let Expr::LocalSet(id, value) = e {
                        if additive.exact_after_root_normalization.contains(id)
                            && write_establishes_exact_i32(
                                value,
                                types,
                                additive.ta_lens,
                                additive.numeric_locals,
                            )
                        {
                            exact_i32.insert(*id);
                        }
                    }
                }
            }
            Stmt::Throw(e) => observe(e, false, cands, types, additive, exact_i32, disq),
            Stmt::Return(opt, _) => {
                if let Some(e) = opt {
                    observe(e, false, cands, types, additive, exact_i32, disq);
                }
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                observe(condition, false, cands, types, additive, exact_i32, disq);
                observe_stmts(then_branch, cands, types, additive, exact_i32, disq, false);
                if let Some(eb) = else_branch {
                    observe_stmts(eb, cands, types, additive, exact_i32, disq, false);
                }
            }
            Stmt::While { condition, body } => {
                observe(condition, false, cands, types, additive, exact_i32, disq);
                observe_stmts(body, cands, types, additive, exact_i32, disq, false);
            }
            Stmt::DoWhile { body, condition } => {
                observe_stmts(body, cands, types, additive, exact_i32, disq, false);
                observe(condition, false, cands, types, additive, exact_i32, disq);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    observe_stmts(
                        std::slice::from_ref(i.as_ref()),
                        cands,
                        types,
                        additive,
                        exact_i32,
                        disq,
                        false,
                    );
                }
                if let Some(c) = condition {
                    observe(c, false, cands, types, additive, exact_i32, disq);
                }
                if let Some(u) = update {
                    observe_discarded(u, cands, types, additive, exact_i32, disq);
                }
                observe_stmts(body, cands, types, additive, exact_i32, disq, false);
            }
            Stmt::Labeled { body, .. } => {
                observe_stmts(
                    std::slice::from_ref(body.as_ref()),
                    cands,
                    types,
                    additive,
                    exact_i32,
                    disq,
                    false,
                );
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                observe_stmts(body, cands, types, additive, exact_i32, disq, false);
                if let Some(c) = catch {
                    observe_stmts(&c.body, cands, types, additive, exact_i32, disq, false);
                }
                if let Some(f) = finally {
                    observe_stmts(f, cands, types, additive, exact_i32, disq, false);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                observe(discriminant, false, cands, types, additive, exact_i32, disq);
                for case in cases {
                    if let Some(t) = &case.test {
                        observe(t, false, cands, types, additive, exact_i32, disq);
                    }
                    observe_stmts(&case.body, cands, types, additive, exact_i32, disq, false);
                }
            }
            _ => {}
        }
    }
}

fn observe(
    e: &Expr,
    coercing: bool,
    cands: &HashSet<u32>,
    types: &HashMap<u32, HirType>,
    additive: &AdditiveCtx<'_>,
    exact_i32: &mut HashSet<u32>,
    disq: &mut HashSet<u32>,
) {
    match e {
        Expr::LocalGet(id) => {
            if cands.contains(id) && !coercing && !exact_i32.contains(id) {
                disq.insert(*id);
            }
        }
        // A `++`/`--` target is already excluded at admission; if one slips
        // through as a read, it is not a coercing observation.
        Expr::Update { id, .. } => {
            if cands.contains(id) {
                disq.insert(*id);
            }
        }
        // Bitwise binary: both operands are `ToInt32`-coerced.
        Expr::Binary {
            op, left, right, ..
        } => {
            let c = is_bitwise_binop(*op);
            observe(left, c, cands, types, additive, exact_i32, disq);
            observe(right, c, cands, types, additive, exact_i32, disq);
        }
        // `~x` coerces its operand via `ToInt32`; `-x`/`+x`/`!x` do NOT make an
        // `undefined`-vs-integer distinction disappear.
        Expr::Unary { op, operand } => {
            observe(
                operand,
                matches!(op, UnaryOp::BitNot),
                cands,
                types,
                additive,
                exact_i32,
                disq,
            );
        }
        // `o[i] = v` as a value is `v` itself, not the element: `undefined`
        // stays `undefined` there.
        Expr::PutValueSet { .. }
        | Expr::IndexSet { .. }
        | Expr::Uint8ArraySet { .. }
        | Expr::BufferIndexSet { .. } => {
            observe_store(e, false, cands, types, additive, exact_i32, disq);
        }
        // Every value but the last is discarded.
        Expr::Sequence(items) => {
            if let Some((last, rest)) = items.split_last() {
                for item in rest {
                    observe_discarded(item, cands, types, additive, exact_i32, disq);
                }
                observe(last, false, cands, types, additive, exact_i32, disq);
            }
        }
        // Assignment rhs: a bare `LocalGet(cand)` here is a copy (not modeled),
        // so it is non-coercing. Nested bitwise sub-expressions re-establish
        // coercing-ness for their own operands. EXCEPTION (wrap-i32): a
        // candidate's own admissible additive write blesses candidate reads
        // at its Add/Sub-operand positions.
        Expr::LocalSet(target, value) => {
            if cands.contains(target)
                && additive_write_admissible(
                    value,
                    types,
                    additive.ta_lens,
                    additive.pool,
                    additive.numeric_locals,
                    additive.not_bigint,
                )
            {
                observe_additive_rhs(value, cands, types, additive, exact_i32, disq);
            } else {
                observe(value, false, cands, types, additive, exact_i32, disq);
            }
        }
        // Closure-touched candidates are already excluded; do not descend.
        Expr::Closure { .. } => {}
        // Every other position is non-coercing: recurse with `coercing = false`
        // so any candidate read there disqualifies it.
        _ => {
            perry_hir::walker::walk_expr_children(e, &mut |c| {
                observe(c, false, cands, types, additive, exact_i32, disq)
            });
        }
    }
}

/// Observation walk for an expression whose value nothing reads: a statement,
/// a `for` update, all but the last of a comma list, as codegen's
/// `FnCtx::discard_this_expr`. A store there observes its value through the
/// element's conversion only.
fn observe_discarded(
    e: &Expr,
    cands: &HashSet<u32>,
    types: &HashMap<u32, HirType>,
    additive: &AdditiveCtx<'_>,
    exact_i32: &mut HashSet<u32>,
    disq: &mut HashSet<u32>,
) {
    if matches!(
        e,
        Expr::PutValueSet { .. }
            | Expr::IndexSet { .. }
            | Expr::Uint8ArraySet { .. }
            | Expr::BufferIndexSet { .. }
    ) {
        observe_store(e, true, cands, types, additive, exact_i32, disq);
    } else {
        observe(e, false, cands, types, additive, exact_i32, disq);
    }
}

/// Observation walk for an element store. Its value is under ToInt32 when all
/// of these hold: nothing reads the assignment's own value (`discarded`), the
/// key is numeric (a named key passes the value to a setter or a data
/// property), and the receiver is declared and proven a typed array of a
/// wrapping integer kind ([`Proofs::stores_to_int32`]). The key itself is no
/// ToInt32 position (`S[l]` with `l == undefined` differs from `S[0]`).
fn observe_store(
    e: &Expr,
    discarded: bool,
    cands: &HashSet<u32>,
    types: &HashMap<u32, HirType>,
    additive: &AdditiveCtx<'_>,
    exact_i32: &mut HashSet<u32>,
    disq: &mut HashSet<u32>,
) {
    // `declared`: the node's own spelling or the binding's declared type names
    // an integer typed array.
    let (object, key, value, offset, declared) = match e {
        Expr::PutValueSet {
            target,
            key,
            value,
            receiver,
            element_offset,
            ..
        } => {
            observe(receiver, false, cands, types, additive, exact_i32, disq);
            let same = matches!((target.as_ref(), receiver.as_ref()),
                (Expr::LocalGet(t), Expr::LocalGet(r)) if t == r);
            let declared = same && receiver_is_int_kind_ta(target, types);
            (target, key, value, *element_offset, declared)
        }
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => (
            object,
            index,
            value,
            element_offset_of(e),
            receiver_is_int_kind_ta(object, types),
        ),
        Expr::Uint8ArraySet {
            array: object,
            index,
            value,
            ..
        }
        | Expr::BufferIndexSet {
            buffer: object,
            index,
            value,
            ..
        } => (object, index, value, element_offset_of(e), true),
        _ => return,
    };
    observe(object, false, cands, types, additive, exact_i32, disq);
    observe(key, false, cands, types, additive, exact_i32, disq);
    let to_int32 = discarded
        && declared
        && numeric_store(e, key, additive)
        && additive.proofs.stores_to_int32(object, offset);
    observe(value, to_int32, cands, types, additive, exact_i32, disq);
}

/// Observation walk for an ADMISSIBLE additive write's RHS: candidate reads at
/// Add/Sub-operand chain positions are blessed (the slot's ToInt32 image is
/// exact there — see `additive_write_admissible`); every other nested position
/// (typed-array INDEX expressions, unmodeled shapes) keeps the strict rule.
fn observe_additive_rhs(
    e: &Expr,
    cands: &HashSet<u32>,
    types: &HashMap<u32, HirType>,
    additive: &AdditiveCtx<'_>,
    exact_i32: &mut HashSet<u32>,
    disq: &mut HashSet<u32>,
) {
    match e {
        // Blessed operand read of a candidate (or a plain non-candidate read
        // — no constraint either way).
        Expr::LocalGet(_) | Expr::Integer(_) | Expr::Number(_) => {}
        Expr::Binary {
            op, left, right, ..
        } if matches!(op, BinaryOp::Add | BinaryOp::Sub) => {
            observe_additive_rhs(left, cands, types, additive, exact_i32, disq);
            observe_additive_rhs(right, cands, types, additive, exact_i32, disq);
        }
        // Bitwise/`~`/`imul` operands are ToInt32/ToUint32-coerced — the
        // strict walk already treats those positions as coercing.
        Expr::Binary {
            op, left, right, ..
        } if is_bitwise_binop(*op) => {
            observe(left, true, cands, types, additive, exact_i32, disq);
            observe(right, true, cands, types, additive, exact_i32, disq);
        }
        Expr::Unary {
            op: UnaryOp::BitNot,
            operand,
        } => {
            observe(operand, true, cands, types, additive, exact_i32, disq);
        }
        Expr::MathImul(left, right) => {
            observe(left, true, cands, types, additive, exact_i32, disq);
            observe(right, true, cands, types, additive, exact_i32, disq);
        }
        // In-bounds-proven typed-array read operand: its INDEX is walked with
        // the strict (non-coercing) rule — a wrapped image used as an index
        // would be disqualifying, exactly as in ordinary code.
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            observe(object, false, cands, types, additive, exact_i32, disq);
            observe(index, false, cands, types, additive, exact_i32, disq);
        }
        Expr::Uint8ArrayGet { .. } | Expr::BufferIndexGet { .. } => {
            observe(e, false, cands, types, additive, exact_i32, disq);
        }
        // Anything else in an "admissible" tree would be a grammar bug —
        // fall back to the strict walk (disqualifying, never unsound).
        _ => observe(e, false, cands, types, additive, exact_i32, disq),
    }
}

#[cfg(test)]
mod tests;
