//! Kind-specialized checked reads of numeric typed arrays. Immutable loop
//! parameters and constructed module bindings use B4's access proof.
//! Other receivers use the same common owner header. Length and storage remain live, including after `.buffer`,
//! resize, detach and a traced backing rewrite. Native arenas keep their
//! disposal-aware runtime path.
use super::FnCtx;
use super::byte_cell::{LaneMem, Owners};
use crate::nanbox::{TAG_UNDEFINED, double_literal};
use crate::types::{DOUBLE, F32, I1, I8, I16, I32, I64};
use anyhow::Result;
use perry_hir::Expr;

pub(crate) fn receiver_kind(ctx: &FnCtx<'_>, object: &Expr) -> Option<u8> {
    if ctx.disable_buffer_fast_path || !super::ta_param_f64_read::ta_param_f64_read_enabled() {
        return None;
    }
    let Expr::LocalGet(id) = object else {
        return None;
    };
    if ctx.reassigned_locals.contains(id) {
        return None;
    }
    // Tracked views own both their native accesses and their proof-aware
    // fallback. Taking a demoted view here bypasses its invalidation evidence
    // (and emits a managed-storage guard that can never admit a native arena).
    // Keep those reads on the existing view/fallback path after an escape,
    // disposal or backing-buffer exposure, too.
    if ctx.receiver_descriptors.contains_buffer_view(id) {
        return None;
    }
    let class = crate::type_analysis::receiver_class_name(ctx, object)
        .or_else(|| match ctx.module_global_proven_types.get(id) {
            Some(perry_hir::types::Type::Named(n)) => Some(n.clone()),
            _ => None,
        })
        .or_else(|| match ctx.local_type_hint(id) {
            Some(perry_hir::types::Type::Named(n)) => Some(n.clone()),
            _ => None,
        })?;
    match class.as_str() {
        "Uint8Array" | "Buffer" if super::u8_buffer_read::u8_inline_read_enabled() => Some(1),
        "Int8Array" => Some(0),
        "Int16Array" => Some(2),
        "Uint16Array" => Some(3),
        "Int32Array" => Some(4),
        "Uint32Array" => Some(5),
        "Float32Array" => Some(6),
        "Float64Array" => Some(7),
        "Uint8ClampedArray" => Some(8),
        "Float16Array" => Some(11),
        _ => None,
    }
}

fn byte_type(ty: &perry_hir::types::Type) -> bool {
    use perry_hir::types::Type;
    match ty {
        Type::Named(name) => matches!(name.as_str(), "Uint8Array" | "Buffer"),
        Type::Union(types) => !types.is_empty() && types.iter().all(byte_type),
        _ => false,
    }
}

/// An annotation selects a checked access, never the value's numeric type.
/// A stable construction or a dominating byte-brand guard proves that a
/// numeric key can only read a byte or undefined.
pub(crate) fn byte_receiver_is_proven(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    let Expr::LocalGet(id) = object else {
        return false;
    };
    if ctx.reassigned_locals.contains(id) {
        return false;
    }
    ctx.stable_local_type_proof(id).is_some_and(byte_type)
        || ctx
            .module_global_proven_types
            .get(id)
            .is_some_and(byte_type)
}

pub(crate) fn byte_read_is_numeric(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    let (object, index) = match expr {
        Expr::Uint8ArrayGet { array, index, .. } => (array, index),
        Expr::BufferIndexGet { buffer, index, .. } => (buffer, index),
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }
            if receiver_kind(ctx, object) == Some(1) =>
        {
            (object, index)
        }
        _ => return false,
    };
    // A nullable read is safe for arithmetic coercion, but undefined as a
    // property key can read an expando. Publish a result fact only for an
    // actual Number key, including the existing admitted loop counters.
    let number_key = byte_read_number_key(ctx, index);
    byte_receiver_is_proven(ctx, object)
        && number_key
        && !crate::type_analysis::expr_may_return_boxed_value_from_raw_f64_fallback(ctx, index)
}

/// A byte read whose key is proven an index in bounds of its view (the loop
/// `i < buf.length`, a guarded window): it reads an integer in `[0, 255]`,
/// never `undefined`. Without this proof the read is a byte or `undefined`,
/// which no integer-valued lowering may take for an integer.
pub(crate) fn byte_read_is_in_bounds(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    let (Expr::Uint8ArrayGet {
        array: object,
        index,
        ..
    }
    | Expr::BufferIndexGet {
        buffer: object,
        index,
        ..
    }) = expr
    else {
        return false;
    };
    let Expr::LocalGet(id) = object.as_ref() else {
        return false;
    };
    if matches!(index.as_ref(), Expr::LocalGet(i) if ctx.receiver_descriptors.has_bounded_index(*id, *i))
    {
        return true;
    }
    !ctx.disable_buffer_fast_path
        && ctx.receiver_descriptors.buffer_view(id).is_some()
        && super::bounds_for_buffer_access_width(ctx, *id, index, 1).allows_inbounds()
}

/// A key that evaluates to a Number: a numeric literal, a Number local that
/// cannot hold `undefined`, or integer arithmetic (`+ - *` and the bitwise
/// operators) over such keys, which is a Number whenever its operands are
/// (`src[idx + 1]`). Division and remainder are excluded; neither the leaves
/// nor these operators can produce `undefined` or a string.
fn byte_read_number_key(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    match index {
        Expr::Number(_) | Expr::Integer(_) => true,
        Expr::LocalGet(id) => {
            !ctx.stable_local_type_proof(id).is_some_and(|ty| {
                fn contains_void(ty: &perry_hir::types::Type) -> bool {
                    match ty {
                        perry_hir::types::Type::Void => true,
                        perry_hir::types::Type::Union(types) => types.iter().any(contains_void),
                        _ => false,
                    }
                }
                contains_void(ty)
            }) && crate::type_analysis::is_numeric_expr(ctx, index)
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            use perry_hir::BinaryOp;
            matches!(
                op,
                BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::BitAnd
                    | BinaryOp::BitOr
                    | BinaryOp::BitXor
                    | BinaryOp::Shl
                    | BinaryOp::Shr
                    | BinaryOp::UShr
            ) && byte_read_number_key(ctx, left)
                && byte_read_number_key(ctx, right)
                && !crate::type_analysis::expr_may_return_boxed_value_from_raw_f64_fallback(
                    ctx, left,
                )
                && !crate::type_analysis::expr_may_return_boxed_value_from_raw_f64_fallback(
                    ctx, right,
                )
        }
        _ => false,
    }
}

/// A key that is a Number on every evaluation, never `undefined`: what
/// [`byte_read_number_key`] admits, or a byte read in bounds of its view.
/// `is_numeric_expr` is weaker here: it also admits a read that may miss
/// (`u8[k]` past the length is `undefined`), and an `undefined` key is the
/// property "undefined", which the receiver may hold as an expando.
pub(crate) fn key_is_number(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    byte_read_number_key(ctx, index)
        || (matches!(
            index,
            Expr::Uint8ArrayGet { .. } | Expr::BufferIndexGet { .. }
        ) && byte_read_is_numeric(ctx, index)
            && byte_read_is_in_bounds(ctx, index))
}

/// Register B4's loop proofs before any body call is emitted. In particular,
/// a callback before the first global-table read must dirty that proof on
/// every iteration, including iterations after its initial admission.
pub(crate) fn prepare_loop_accesses(ctx: &mut FnCtx<'_>, body: &[perry_hir::Stmt]) {
    if ctx.is_async_fn
        || ctx.disable_buffer_fast_path
        || !super::ta_param_f64_read::ta_param_f64_read_enabled()
    {
        return;
    }
    // Declared types only select a checked brand guard; they are not admission
    // evidence. Register before initializers too, since a loop-local initializer
    // can call back while the same receiver survives from an earlier iteration.
    let mut declared = std::collections::HashMap::new();
    crate::boxed_vars::collect_let_types_in_stmts(body, &mut declared);
    let mut referenced = std::collections::HashSet::new();
    crate::collectors::collect_ref_ids_in_stmts(body, &mut referenced);
    let ids: std::collections::BTreeSet<u32> = referenced.into_iter().collect();
    for id in ids {
        if ctx.boxed_vars.contains(&id)
            || (!ctx.module_global_proven_types.contains_key(&id)
                && !ctx.locals.contains_key(&id)
                && !declared.contains_key(&id))
            || !super::u8_buffer_read::loop_param_is_accessed(body, id)
        {
            continue;
        }
        let Some(kind) = receiver_kind(ctx, &Expr::LocalGet(id)).or_else(|| {
            (!ctx.reassigned_locals.contains(&id)
                && !ctx.receiver_descriptors.contains_buffer_view(id)
                && super::u8_buffer_read::u8_inline_read_enabled()
                && declared.get(&id).is_some_and(byte_type))
            .then_some(1)
        }) else {
            continue;
        };
        let brand = [super::byte_cell::brand_for_kind(kind)];
        let brands = if kind == 1 {
            &super::u8_buffer_read::U8_BRANDS[..]
        } else {
            &brand[..]
        };
        let mut access = super::byte_cell::install_loop_access(ctx, id, brands);
        // Construction plus the existing single-definition/no-reassignment
        // proof makes this binding invariant. Calls still dirty its storage
        // proof, including detach, resize and moving collection.
        if ctx.module_globals.contains_key(&id) && ctx.module_global_proven_types.contains_key(&id)
        {
            access.fixed_receiver = true;
            ctx.receiver_descriptors
                .materialize_byte_view_param(id, access);
        }
    }
}

pub(crate) fn materialize_param(ctx: &mut FnCtx<'_>, id: u32, boxed: &str, kind: u8) {
    let brand = [super::byte_cell::brand_for_kind(kind)];
    let brands = if kind == 1 {
        &super::u8_buffer_read::U8_BRANDS[..]
    } else {
        &brand[..]
    };
    super::byte_cell::materialize_param(ctx, id, boxed, brands);
}

pub(crate) fn try_lower(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
    number_context: bool,
) -> Result<Option<String>> {
    let want = if number_context {
        Want::Number
    } else {
        Want::Value
    };
    Ok(try_lower_want(ctx, object, index, element_offset, want)?.map(|read| read.num))
}

/// How the consumer of an element read takes its value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Want {
    /// The JS value: `undefined` out of bounds.
    Value,
    /// A ToNumber consumer that needs nothing else (`- * / %`, the `+` of
    /// two proven Numbers): NaN out of bounds, every cold arm coerced.
    Number,
    /// R-OOB-NAN: a consumer whose generic semantics need the raw value
    /// whenever it is no Number (`+`, `< <= > >=`): see [`NumberRead`].
    NumberRead,
}

/// An element read in number form (R-OOB-NAN).
///
/// `num` is ToNumber of the read on every arm where that is all the consumer
/// needs: the element, NaN out of bounds (ToNumber(`undefined`)), and a cold
/// arm's Number or `undefined`. `exotic` is true only on a cold arm whose
/// complete `[[Get]]` gave anything else (a lying receiver's string, object,
/// BigInt, ...); `raw` is then that value, and in general the JS value the
/// read yields (`undefined` out of bounds), so the consumer can run its own
/// generic semantics on it. Hot arms have `exotic` = false, so out of bounds
/// costs the consumer nothing. In [`Want::Value`] / [`Want::Number`] form
/// `raw` is `num` and `exotic` is `false`.
pub(crate) struct NumberRead {
    pub num: String,
    pub raw: String,
    pub exotic: String,
}

/// Can [`try_lower_want`] lower this read? Pure: the R-OOB-NAN consumers must
/// know before they lower either operand.
pub(crate) fn applies(ctx: &FnCtx<'_>, object: &Expr, index: &Expr, element_offset: u32) -> bool {
    if !matches!(object, Expr::LocalGet(_)) {
        return super::typed_element::read_applies(ctx, object, index, element_offset);
    }
    // R-TA-SITE-DECL: a proven site takes the facts' single path, not this
    // declaration-selected tier.
    if super::typed_element::taken_site_kind(ctx, element_offset).is_some()
        && super::typed_element::read_applies(ctx, object, index, element_offset)
    {
        return true;
    }
    receiver_kind(ctx, object).is_some() && !super::compare::is_proven_symbol_expr(ctx, index)
}

/// The element-fact site of an element read or store (`IndexGet` and the
/// HIR's declared-byte spellings); 0 = no site.
pub(crate) fn element_offset_of(e: &Expr) -> u32 {
    match e {
        Expr::IndexGet { element_offset, .. }
        | Expr::IndexSet { element_offset, .. }
        | Expr::Uint8ArrayGet { element_offset, .. }
        | Expr::BufferIndexGet { element_offset, .. }
        | Expr::Uint8ArraySet { element_offset, .. }
        | Expr::BufferIndexSet { element_offset, .. } => *element_offset,
        _ => 0,
    }
}

/// A cold arm's complete `[[Get]]` result `raw` in [`NumberRead`] form: a
/// Number is its own ToNumber, `undefined` is NaN, anything else is exotic.
/// No call: one tag test and one compare.
pub(crate) fn cold_number_read(ctx: &mut FnCtx<'_>, raw: &str) -> (String, String) {
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(raw);
    let abs = blk.and(I64, &bits, "9223372036854775807");
    let boxed = blk.icmp_ugt(I64, &abs, "9221120237041090560"); // > 0x7FF8_0000_0000_0000
    let undef = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
    let num = blk.select(I1, &boxed, DOUBLE, "0x7FF8000000000000", raw);
    let defined = blk.xor(I1, &undef, "true");
    let exotic = blk.and(I1, &boxed, &defined);
    (num, exotic)
}

/// [`try_lower`] in any [`Want`] form.
pub(crate) fn try_lower_want(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
    want: Want,
) -> Result<Option<NumberRead>> {
    if !matches!(object, Expr::LocalGet(_)) {
        return super::typed_element::try_lower_read_want(ctx, object, index, element_offset, want);
    }
    // R-TA-SITE-DECL: the facts prove every receiver value of this site an
    // owner of one kind: the single proven path (no hoisted twin, no owner
    // test) replaces this declaration-selected tier.
    if super::typed_element::taken_site_kind(ctx, element_offset).is_some()
        && let Some(read) =
            super::typed_element::try_lower_read_want(ctx, object, index, element_offset, want)?
    {
        return Ok(Some(read));
    }
    let Some(kind) = receiver_kind(ctx, object) else {
        return Ok(None);
    };
    // Symbol keys have a separate property resolver. Other keys retain full
    // ToPropertyKey on the cold arm, including object keys that mutate storage.
    if super::compare::is_proven_symbol_expr(ctx, index) {
        return Ok(None);
    }
    let integer_index = super::index_get::numeric_index_has_integer_array_index_proof(ctx, index);
    let number_key = key_is_number(ctx, index);
    crate::rooting::with_operands_rooted(ctx, &[object, index], |ctx, values| {
        let brand = [super::byte_cell::brand_for_kind(kind)];
        let brands = if kind == 1 {
            &super::u8_buffer_read::U8_BRANDS[..]
        } else {
            &brand[..]
        };
        let proof = super::u8_buffer_read::byte_view_param_for(
            ctx,
            object,
            &values[0],
            brands,
            Owners::MaybeShared,
        );
        Ok(Some(emit_get(
            ctx,
            &values[0],
            &values[1],
            kind,
            proof.as_ref(),
            GetMode {
                want,
                integer_index,
                number_key,
            },
        )))
    })
}

/// The guarded element read of [`try_lower`] for a receiver this module's
/// declaration test did not select (a tracked byte view whose own tier wants
/// an integer key): the brand/owner header test, the Number-key range and
/// exactness tests, the live-length bounds test and the load. Every miss
/// keeps the complete `[[Get]]`: another typed-array kind reads its own
/// element, anything else (a string key, a lying receiver) `js_dyn_index_get`.
/// Symbol keys never reach here (the callers route them to the symbol
/// resolver first).
pub(crate) fn emit_get_any_key(ctx: &mut FnCtx<'_>, object: &str, key: &str, kind: u8) -> String {
    emit_get(
        ctx,
        object,
        key,
        kind,
        None,
        GetMode {
            want: Want::Value,
            integer_index: false,
            number_key: false,
        },
    )
    .num
}

/// The blocks of one admission ([`emit_admission`]), in the order it fills
/// them.
struct AdmissionBlocks {
    guard: usize,
    index: usize,
    bounds: usize,
    storage: usize,
    load: usize,
}

fn admission_blocks(ctx: &mut FnCtx<'_>) -> AdmissionBlocks {
    AdmissionBlocks {
        guard: ctx.new_block("ta.read.guard"),
        index: ctx.new_block("ta.read.index"),
        bounds: ctx.new_block("ta.read.bounds"),
        storage: ctx.new_block("ta.read.storage"),
        load: ctx.new_block("ta.read.load"),
    }
}

/// Where each failing test of an admission goes.
struct Misses<'a> {
    /// The receiver is no cell of the expected kind (or its hoisted proof
    /// does not hold).
    receiver: &'a str,
    /// A Number key that is no index below the live length: the read is
    /// `undefined`.
    no_element: &'a str,
    /// The key may be no Number: a NaN-boxed key goes here (the complete
    /// `[[Get]]`). `None`: every key outside the index range takes
    /// `no_element`.
    boxed_key: Option<&'a str>,
}

/// The element kind and its proof.
#[derive(Clone, Copy)]
pub(crate) struct AdmittedKind<'a> {
    pub(crate) kind: u8,
    pub(crate) proof: Option<&'a crate::collectors::ByteViewParamAccess>,
    pub(crate) integer_index: bool,
}

/// The admission of the element read `object[key]` for a receiver of `kind`:
/// the receiver test (the brand/owner header, or the hoisted loop proof), the
/// Number-key range and exactness tests and the live-length bounds test.
/// Returns the element's address; the current block is the one that loads it,
/// with [`LaneMem::shared`]: the admission lets a fixed SharedArrayBuffer in.
fn emit_admission(
    ctx: &mut FnCtx<'_>,
    blocks: &AdmissionBlocks,
    object: &str,
    key: &str,
    AdmittedKind {
        kind,
        proof,
        integer_index,
    }: AdmittedKind<'_>,
    misses: &Misses<'_>,
    drop_bounds: bool,
) -> String {
    let guard_l = ctx.block_label(blocks.guard);
    let index_l = ctx.block_label(blocks.index);
    let bounds_l = ctx.block_label(blocks.bounds);
    let storage_l = ctx.block_label(blocks.storage);
    let load_l = ctx.block_label(blocks.load);
    let brand = [super::byte_cell::brand_for_kind(kind)];
    let brands = if kind == 1 {
        &super::u8_buffer_read::U8_BRANDS[..]
    } else {
        &brand[..]
    };
    let access = if let Some(param) = proof {
        let admitted = ctx.new_block("ta.read.hoisted");
        let admitted_l = ctx.block_label(admitted);
        ctx.block()
            .cond_br(&param.valid_i1, &admitted_l, misses.receiver);
        ctx.current_block = admitted;
        let len = ctx.block().load(I32, &param.length_slot);
        super::byte_cell::Access {
            shared: String::new(),
            word: String::new(),
            raw: String::new(),
            owner: String::new(),
            data: param.data_i64.clone(),
            len,
        }
    } else {
        super::byte_cell::resolve(ctx, object, brands, Owners::MaybeShared, misses.receiver)
    };
    let admitted_storage = "true".to_owned();
    ctx.block().br(&guard_l);
    ctx.current_block = blocks.guard;
    let range = if integer_index {
        "true".to_owned()
    } else {
        let ge = ctx.block().fcmp("oge", key, "0.0");
        let lt = ctx.block().fcmp("olt", key, "4294967295.0");
        ctx.block().and(I1, &ge, &lt)
    };
    let range = ctx.block().and(I1, &range, &admitted_storage);
    // The receiver is a typed array of this kind: its [[Get]] of a Number
    // key never consults the prototype. ToPropertyKey of a Number is its
    // canonical numeric string, so a key that is no valid integer index
    // (negative, fractional, NaN, infinite, past 2^32 - 2) reads `undefined`
    // like an index past the length: the out-of-bounds arm, no call. Only
    // a key that may be no Number keeps the complete `[[Get]]`.
    match misses.boxed_key {
        None => ctx.block().cond_br(&range, &index_l, misses.no_element),
        Some(slow_l) => {
            let not_index = ctx.new_block("ta.read.not_index");
            let not_index_l = ctx.block_label(not_index);
            ctx.block().cond_br(&range, &index_l, &not_index_l);
            ctx.current_block = not_index;
            let bits = ctx.block().bitcast_double_to_i64(key);
            let abs = ctx.block().and(I64, &bits, "9223372036854775807");
            let boxed = ctx.block().icmp_ugt(I64, &abs, "9221120237041090560");
            ctx.block().cond_br(&boxed, slow_l, misses.no_element);
        }
    }
    ctx.current_block = blocks.index;
    let idx = ctx.block().fptosi(DOUBLE, key, I64);
    let exact = if integer_index {
        "true".to_owned()
    } else {
        let back = ctx.block().sitofp(I64, &idx, DOUBLE);
        ctx.block().fcmp("oeq", key, &back)
    };
    // `range` held: the key is a Number, so an inexact one is a fraction.
    ctx.block().cond_br(&exact, &bounds_l, misses.no_element);
    ctx.current_block = blocks.bounds;
    let len = ctx.block().zext(I32, &access.len, I64);
    let in_bounds = ctx.block().icmp_ult(I64, &idx, &len);
    let in_bounds = if drop_bounds {
        "true".to_owned()
    } else {
        in_bounds
    };
    ctx.block()
        .cond_br(&in_bounds, &storage_l, misses.no_element);
    ctx.current_block = blocks.storage;
    ctx.block().br(&load_l);
    ctx.current_block = blocks.load;
    let data = access.data;
    let width: u32 = match kind {
        0 | 1 | 8 => 1,
        2 | 3 | 11 => 2,
        4..=6 => 4,
        _ => 8,
    };
    let off = ctx
        .block()
        .shl(I64, &idx, &width.trailing_zeros().to_string());
    let addr = ctx.block().add(I64, &data, &off);
    ctx.block().inttoptr(I64, &addr)
}

/// The element kind and its key.
#[derive(Clone, Copy)]
pub(crate) struct AddressedKind {
    pub(crate) kind: u8,
    pub(crate) integer_index: bool,
}

/// R-INT-CMP-U8: the address of the element `object[key]` this tier reads
/// for the binding `object` (`receiver_kind` named `kind`), for a consumer
/// that has its own lowering of every miss. The tests are [`emit_get`]'s
/// (the same admission); each one that fails goes to `miss`. `boxed` and
/// `key` are the lowered receiver and key. `drop_bounds` is a negative
/// control only.
pub(crate) fn emit_address_or_miss(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    boxed: &str,
    key: &str,
    AddressedKind {
        kind,
        integer_index,
    }: AddressedKind,
    miss: &str,
    drop_bounds: bool,
) -> String {
    let brand = [super::byte_cell::brand_for_kind(kind)];
    let brands = if kind == 1 {
        &super::u8_buffer_read::U8_BRANDS[..]
    } else {
        &brand[..]
    };
    let proof =
        super::u8_buffer_read::byte_view_param_for(ctx, object, boxed, brands, Owners::MaybeShared);
    let blocks = admission_blocks(ctx);
    let misses = Misses {
        receiver: miss,
        no_element: miss,
        boxed_key: None,
    };
    emit_admission(
        ctx,
        &blocks,
        boxed,
        key,
        AdmittedKind {
            kind,
            proof: proof.as_ref(),
            integer_index,
        },
        &misses,
        drop_bounds,
    )
}

/// What the read wants, and what its key is.
#[derive(Clone, Copy)]
pub(crate) struct GetMode {
    pub(crate) want: Want,
    pub(crate) integer_index: bool,
    pub(crate) number_key: bool,
}

fn emit_get(
    ctx: &mut FnCtx<'_>,
    object: &str,
    key: &str,
    kind: u8,
    proof: Option<&crate::collectors::ByteViewParamAccess>,
    GetMode {
        want,
        integer_index,
        number_key,
    }: GetMode,
) -> NumberRead {
    let number_context = want != Want::Value;
    if crate::verify_facts::in_cold_body() {
        let raw = ctx.block().call(
            DOUBLE,
            "js_dyn_index_get",
            &[(DOUBLE, object), (DOUBLE, key)],
        );
        let (num, exotic) = match want {
            Want::Value => (raw.clone(), "false".to_owned()),
            Want::Number => (
                ctx.block()
                    .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &raw)]),
                "false".to_owned(),
            ),
            Want::NumberRead => cold_number_read(ctx, &raw),
        };
        return NumberRead { num, raw, exotic };
    }
    let blocks = admission_blocks(ctx);
    // Not a cold arm. A read past the end is a result, not a slow path: the
    // block is empty (it hands `undefined` to the merge), so it holds no call
    // site, and a cold call site is the only statement the weights restored
    // after the optimizer are derived from (`inprocess/cold_paths.rs`).
    // Created cold it would get the emitter's weight on the bounds test and
    // nothing afterwards: the half of the rule that was measured slower.
    let oob = ctx.new_block("ta.read.oob");
    let other_kind = ctx.new_block("ta.read.other_kind");
    let slow = ctx.new_cold_block("ta.read.slow");
    let done = ctx.new_block("ta.read.done");
    let oob_l = ctx.block_label(oob);
    let other_kind_l = ctx.block_label(other_kind);
    let slow_l = ctx.block_label(slow);
    let done_l = ctx.block_label(done);
    let misses = Misses {
        receiver: &other_kind_l,
        no_element: &oob_l,
        boxed_key: (!number_key).then_some(slow_l.as_str()),
    };
    let ptr = emit_admission(
        ctx,
        &blocks,
        object,
        key,
        AdmittedKind {
            kind,
            proof,
            integer_index,
        },
        &misses,
        false,
    );
    let value = emit_element(ctx.block(), LaneMem::shared(), &ptr, kind);
    let load_end = ctx.block().label.clone();
    ctx.block().br(&done_l);
    ctx.current_block = oob;
    let undefined = double_literal(if number_context {
        f64::NAN
    } else {
        f64::from_bits(TAG_UNDEFINED)
    });
    let undefined_raw = double_literal(f64::from_bits(TAG_UNDEFINED));
    let oob_end = ctx.block().label.clone();
    ctx.block().br(&done_l);
    // The receiver is no cell of the expected kind: a typed array of another
    // kind still reads its element directly (a Number key; the runtime
    // entry dispatches on the cell's own kind), anything else is the
    // complete indexed read.
    ctx.current_block = other_kind;
    let (raw, any_typed) = super::byte_cell::any_typed_array_guard(ctx, object);
    let any_idx = ctx.new_cold_block("ta.read.any_kind");
    let any_l = ctx.block_label(any_idx);
    ctx.block().cond_br(&any_typed, &any_l, &slow_l);
    ctx.current_block = any_idx;
    let any_value = ctx.block().call(
        DOUBLE,
        "js_typed_array_get_number_key",
        &[(I64, &raw), (DOUBLE, key)],
    );
    let any_raw = any_value.clone();
    let mut any_exotic = "false".to_owned();
    let (any_value, any_end) = if want == Want::NumberRead {
        let (num, exotic) = cold_number_read(ctx, &any_value);
        any_exotic = exotic;
        (num, ctx.block().label.clone())
    } else if number_context {
        // A Number element is its own ToNumber; only `undefined` (no such
        // element) and a BigInt element take the coercion.
        let coerce_idx = ctx.new_block("ta.read.any_coerce");
        let coerce_l = ctx.block_label(coerce_idx);
        let number_idx = ctx.new_block("ta.read.any_number");
        let number_l = ctx.block_label(number_idx);
        let bits = ctx.block().bitcast_double_to_i64(&any_value);
        let abs = ctx.block().and(I64, &bits, "9223372036854775807");
        let boxed = ctx.block().icmp_ugt(I64, &abs, "9221120237041090560"); // > 0x7FF8_0000_0000_0000
        let call_end = ctx.block().label.clone();
        ctx.block().cond_br(&boxed, &coerce_l, &number_l);
        ctx.current_block = coerce_idx;
        let coerced = ctx
            .block()
            .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &any_value)]);
        let coerce_end = ctx.block().label.clone();
        ctx.block().br(&number_l);
        ctx.current_block = number_idx;
        let v = ctx
            .block()
            .phi(DOUBLE, &[(&any_value, &call_end), (&coerced, &coerce_end)]);
        (v, ctx.block().label.clone())
    } else {
        (any_value, ctx.block().label.clone())
    };
    ctx.block().br(&done_l);
    ctx.current_block = slow;
    // Preserve the boxed receiver on every miss. A lying annotation may
    // supply an SSO string or a primitive whose masked bits are no address.
    let _fallback_decision = crate::fallback_diag::decision(
        "typed element guard declined; complete dynamic indexed semantics required",
        "receiver brand/index/value admissibility",
    );
    let fallback = ctx.block().call(
        DOUBLE,
        "js_dyn_index_get",
        &[(DOUBLE, object), (DOUBLE, key)],
    );
    let fallback_raw = fallback.clone();
    let mut fallback_exotic = "false".to_owned();
    let fallback = if want == Want::NumberRead {
        let (num, exotic) = cold_number_read(ctx, &fallback);
        fallback_exotic = exotic;
        num
    } else if number_context {
        ctx.block()
            .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &fallback)])
    } else {
        fallback
    };
    let slow_end = ctx.block().label.clone();
    ctx.block().br(&done_l);
    ctx.current_block = done;
    let num = ctx.block().phi(
        DOUBLE,
        &[
            (&value, &load_end),
            (&undefined, &oob_end),
            (&any_value, &any_end),
            (&fallback, &slow_end),
        ],
    );
    if want != Want::NumberRead {
        return NumberRead {
            raw: num.clone(),
            num,
            exotic: "false".to_owned(),
        };
    }
    let raw = ctx.block().phi(
        DOUBLE,
        &[
            (&value, &load_end),
            (&undefined_raw, &oob_end),
            (&any_raw, &any_end),
            (&fallback_raw, &slow_end),
        ],
    );
    let exotic = ctx.block().phi(
        I1,
        &[
            ("false", &load_end),
            ("false", &oob_end),
            (&any_exotic, &any_end),
            (&fallback_exotic, &slow_end),
        ],
    );
    NumberRead { num, raw, exotic }
}

/// Read one lane of the exact element width as a Number. `mem` says whether
/// the admission behind `ptr` lets shared storage in (`byte_cell::Owners`).
pub(crate) fn emit_element(
    blk: &mut crate::block::LlBlock,
    mem: LaneMem,
    ptr: &str,
    kind: u8,
) -> String {
    let ty = match kind {
        0 | 1 | 8 => I8,
        2 | 3 | 11 => I16,
        4..=6 => I32,
        _ => I64,
    };
    let lane = super::byte_cell::lane_load(blk, mem, ty, ptr);
    match kind {
        0 | 2 | 4 => blk.sitofp(ty, &lane, DOUBLE),
        1 | 3 | 5 | 8 => blk.uitofp(ty, &lane, DOUBLE),
        6 => {
            let f = blk.bitcast_i32_to_float(&lane);
            let f = blk.fpext(F32, &f, DOUBLE);
            super::nanbox_inline::canonicalize_lane_f64(blk, &f)
        }
        7 => {
            let f = blk.bitcast_i64_to_double(&lane);
            super::nanbox_inline::canonicalize_lane_f64(blk, &f)
        }
        11 => emit_half(blk, &lane),
        _ => unreachable!(),
    }
}

/// Half-to-double conversion is exact: normal exponents/mantissas are rebased
/// as bits; subnormals are integer multiples of 2^-24. Preserve signed zero,
/// infinities and canonical numeric NaNs without a runtime call or double
/// rounding. Stores retain the existing direct f64-to-half rounding helper.
fn emit_half(blk: &mut crate::block::LlBlock, lane: &str) -> String {
    let bits = blk.zext(I16, lane, I64);
    let magnitude = blk.and(I64, &bits, "32767");
    let exp = blk.and(I64, &bits, "31744");
    let mant = blk.and(I64, &bits, "1023");
    let normal = blk.add(I64, &magnitude, "1032192"); // (1023-15) << 10
    let normal = blk.shl(I64, &normal, "42");
    let special = blk.icmp_eq(I64, &exp, "31744");
    let nan = blk.icmp_ne(I64, &mant, "0");
    let special_bits = blk.select(I1, &nan, I64, "9221120237041090560", "9218868437227405312");
    let encoded = blk.select(I1, &special, I64, &special_bits, &normal);
    let sign = blk.and(I64, &bits, "32768");
    let sign = blk.shl(I64, &sign, "48");
    let encoded = blk.or(I64, &encoded, &sign);
    let normal = blk.bitcast_i64_to_double(&encoded);
    let sub = blk.uitofp(I64, &mant, DOUBLE);
    let sub = blk.fmul(&sub, &double_literal(2f64.powi(-24)));
    let sub_bits = blk.bitcast_double_to_i64(&sub);
    let sub_bits = blk.or(I64, &sub_bits, &sign);
    let sub = blk.bitcast_i64_to_double(&sub_bits);
    let zero_exp = blk.icmp_eq(I64, &exp, "0");
    let value = blk.select(I1, &zero_exp, DOUBLE, &sub, &normal);
    super::nanbox_inline::canonicalize_lane_f64(blk, &value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::{LlBlock, RegCounter};
    use perry_hir::{Function, Module, Param, Stmt, types::Type};
    use std::rc::Rc;

    #[test]
    fn typed_loop_reads_resolve_kind_once_and_keep_live_storage() {
        for name in [
            "Int8Array",
            "Uint8ClampedArray",
            "Int16Array",
            "Uint16Array",
            "Int32Array",
            "Uint32Array",
            "Float16Array",
            "Float32Array",
            "Float64Array",
        ] {
            let param = |id, name: &str, ty| Param {
                byte_offset: 0,
                id,
                name: name.to_owned(),
                ty,
                default: None,
                decorators: vec![],
                is_rest: false,
                optional: false,
                arguments_object: None,
            };
            let mut module = Module::new("typed_loop_read.ts");
            module.functions.push(Function {
                byte_offset: 0,
                id: 10,
                name: "scan".to_owned(),
                type_params: vec![],
                params: vec![
                    param(1, "a", Type::Named(name.to_owned())),
                    param(2, "i", Type::Number),
                ],
                return_type: Type::Any,
                body: vec![Stmt::While {
                    condition: Expr::LocalGet(2),
                    body: vec![Stmt::Return(
                        Some(Expr::IndexGet {
                            element_offset: 0,
                            byte_offset: 0,
                            byte_end: 0,
                            object: Box::new(Expr::LocalGet(1)),
                            index: Box::new(Expr::LocalGet(2)),
                        }),
                        0,
                    )],
                }],
                is_async: false,
                is_generator: false,
                is_strict: true,
                is_exported: false,
                captures: vec![],
                decorators: vec![],
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            });
            let ir = String::from_utf8(
                crate::compile_module(
                    &module,
                    crate::CompileOptions {
                        emit_ir_only: true,
                        ..Default::default()
                    },
                )
                .unwrap(),
            )
            .unwrap();
            let bodies: Vec<_> = ir
                .split("\ndefine")
                .filter(|body| {
                    body.lines().next().is_some_and(|head| {
                        head.contains("double @perry_fn")
                            && head.contains("scan")
                            && body.contains("ta.read.load")
                    })
                })
                .collect();
            assert!(!bodies.is_empty());
            for body in bodies {
                assert!(
                    !body.contains("@PERRY_TA_KIND_CACHE")
                        && !body.contains("@PERRY_U8_INLINE_CACHE")
                );
                let marker = body
                    .lines()
                    .find(|l| l.contains("; bytes.hoist.roots "))
                    .expect("one owner/receiver hoist");
                let roots = crate::testing::root_slots::bound_slots(body);
                {
                    let field = "receiver=";
                    let slot = marker
                        .split(field)
                        .nth(1)
                        .unwrap()
                        .split_whitespace()
                        .next()
                        .unwrap();
                    let slot = format!("%{slot}");
                    assert!(
                        roots.contains_key(&slot)
                            || body.contains(&format!("{slot} = alloca ptr addrspace(1)")),
                        "{name}: {field}{slot} must be a statepoint root"
                    );
                }
                assert!(
                    body.contains("ta.read.hoisted") && body.contains("ta.read.oob"),
                    "{name}: hoisted storage/bounds missing"
                );
                assert!(
                    !body.contains("tav.width")
                        && !body.contains("call double @js_typed_array_get("),
                    "{name}: per-element dispatch returned"
                );
            }
        }
    }

    #[test]
    fn element_loads_keep_width_sign_and_leaf_conversion() {
        for kind in [0, 1, 2, 3, 4, 5, 6, 7, 8, 11] {
            let mut blk = LlBlock::new("entry.0", Rc::new(RegCounter::new()));
            emit_element(&mut blk, LaneMem::Plain, "%data", kind);
            let ir = blk.to_ir();
            if matches!(kind, 0 | 2 | 4) {
                assert!(ir.contains("sitofp"));
            }
            if matches!(kind, 1 | 3 | 5 | 8) {
                assert!(ir.contains("uitofp"));
            }
            if kind == 11 {
                assert!(ir.contains("shl i64") && !ir.contains("call double"));
            }
            assert!(ir.contains("load ") && !ir.contains("load atomic") && !ir.contains("asm"));
        }
    }
}
