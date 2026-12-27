//! Typed-array element access selected by a PROVEN or DECLARED element kind.
//!
//! R-TA-KIND: the whole-program facts select this lowering where they prove
//! the receiver's kind (`selected_kind`): a field read `o.f` the facts prove a
//! stable typed array (F6, `wpfacts_access::ta_field_kind`), or a binding
//! read whose every value is one non-escaping intrinsic owner
//! (`indexed_owners`) and that no declaration-selected tier takes. Then the
//! owner tests below are not emitted; the bounds test always is.
//!
//! R-TA-SITE: the facts prove the kind per element site (`site_kind`, wpfacts
//! `ta_elements`): every receiver value of the site, at every copy, is an
//! owner birth `new K(n)` of one kind, never null or undefined. Any receiver
//! expression (a field read, a reassigned or nullable binding) then takes
//! the arm with no owner test; the bounds test always runs, and reads the
//! cell's live length at each access (a detached owner has length 0).
//!
//! R-TA-SITE-NULLISH: the receiver may also be `null` or `undefined`
//! (`Proof::OwnerOrNullish`). The arm then runs step 1 below alone: a heap
//! pointer is the proven owner, and `null` / `undefined` leave through the
//! runtime exit, whose `[[Get]]` / `[[Set]]` throws the TypeError. Only the
//! emitters of this module take such a site (`site_kind` stays owner-only).
//!
//! R-TA-VIEW (`Proof::OwnerOrView`): a site the facts list in
//! `ta_view_elements` may also receive a
//! `subarray` view of an owner of the site's kind (wpfacts: no member of the
//! view's family has its buffer observed or reached unknown code, so its
//! owner is never detached, transferred or resized). Its proven arm reads
//! the cell's own length and selects the element base by representation:
//! an owner's storage, or a view's owner's storage plus the view's fixed
//! byte offset (`emit_cell_data_base`). No test sends a view elsewhere.
//!
//! R-TA-SITE-NULLISH-VIEW (`Proof::OwnerOrViewOrNullish`): a view site whose
//! receiver may also be `null` or `undefined`. The receiver test of
//! R-TA-SITE-NULLISH, then the base selection of R-TA-VIEW: a heap pointer
//! is the proven owner or view, and `null` / `undefined` leave through the
//! same runtime exit at the same point, which throws the TypeError.
//!
//! Otherwise a receiver whose declared type is a typed array (a class-field
//! read `o.f` with `f: Int32Array`) selects it. The declaration only selects
//! it; the value's own header proves it, in O(1), at every access:
//!
//! 1. the value is a heap pointer (the shared receiver range test of
//!    `receiver_range`, as the class-field guard uses);
//! 2. its header's type byte is exactly the declared kind's OWNER brand (a view
//!    carries `BYTES_TYPE_VIEW` and fails; a detached owner has length 0 and
//!    fails the bounds test). A store needs no integrity test: freezing an
//!    owner with elements throws (`js_object_freeze`), and an empty one fails
//!    the bounds test;
//! 3. the key is an exact integer below the live length (one unsigned compare,
//!    which also rejects a negative key);
//! 4. the element is read or written at the kind's width. Elements are raw
//!    bytes: no barrier, no width dispatch.
//!
//! Every other case leaves through ONE shared runtime exit, the complete
//! `[[Get]]` (`js_dyn_index_get`) or `[[Set]]` (`js_dyn_index_set_strict`):
//! out of bounds, a non-integral or non-Number key, a non-Number store value,
//! views, detached or resizable buffers, another kind, a lying annotation, and
//! the BigInt kinds (which emit only the exit). The inline part is emitted by
//! this one emitter for every kind; there are no per-site runtime bodies.
//!
//! An element read's inline arm yields a raw double, so a relational compare
//! against a Number tests the ordered case inline (`ucomisd`) and gives the
//! unordered case (NaN, `undefined`, anything a lying annotation produced) to
//! the runtime's relational helper. That is exact for every value.
use super::FnCtx;
use super::byte_cell::LaneMem;
use super::fixed_owner::FixedOwner;
use super::ta_element_read::{NumberRead, Want};
use crate::types::{DOUBLE, F32, I1, I8, I16, I32, I64};
use anyhow::Result;
use perry_hir::types::Type as HirType;
use perry_hir::{BinaryOp, CompareOp, Expr};

pub(crate) mod bigint;

/// `BYTES_OUT_OF_LINE` within the low byte of the header's `_reserved` flags.
const OUT_OF_LINE_FLAG: i8 = crate::runtime_abi::BYTES_OUT_OF_LINE as u8 as i8;

pub(crate) const KIND_UINT8: u8 = 1;
const KIND_UINT8_CLAMPED: u8 = 8;
const KIND_BIGINT64: u8 = 9;
const KIND_BIGUINT64: u8 = 10;
const KIND_FLOAT16: u8 = 11;

fn name_kind(name: &str) -> Option<u8> {
    Some(match name {
        "Int8Array" => 0,
        "Uint8Array" | "Buffer" => KIND_UINT8,
        "Int16Array" => 2,
        "Uint16Array" => 3,
        "Int32Array" => 4,
        "Uint32Array" => 5,
        "Float32Array" => 6,
        "Float64Array" => 7,
        "Uint8ClampedArray" => KIND_UINT8_CLAMPED,
        "BigInt64Array" => KIND_BIGINT64,
        "BigUint64Array" => KIND_BIGUINT64,
        "Float16Array" => KIND_FLOAT16,
        _ => return None,
    })
}

pub(crate) fn type_kind(ty: &HirType) -> Option<u8> {
    match ty {
        HirType::Named(name) => name_kind(name),
        HirType::Generic { base, .. } => name_kind(base),
        _ => None,
    }
}

pub(crate) fn is_bigint(kind: u8) -> bool {
    matches!(kind, KIND_BIGINT64 | KIND_BIGUINT64)
}

fn width_shift(kind: u8) -> u32 {
    match kind {
        0 | KIND_UINT8 | KIND_UINT8_CLAMPED => 0,
        2 | 3 | KIND_FLOAT16 => 1,
        4..=6 => 2,
        _ => 3,
    }
}

/// The element kind the receiver's DECLARATION names, for a receiver this
/// lowering owns: a field read `o.f` whose holder's declared class gives `f` a
/// typed-array type. Locals, parameters and module bindings keep
/// `ta_element_read`, which carries their hoisted loop proofs.
pub(crate) fn declared_kind(ctx: &FnCtx<'_>, object: &Expr) -> Option<u8> {
    if ctx.disable_buffer_fast_path {
        return None;
    }
    let Expr::PropertyGet {
        object: holder,
        property,
        ..
    } = object
    else {
        return None;
    };
    let class = crate::type_analysis::receiver_class_name(ctx, holder)
        .or_else(|| super::property_get::guarded_declared_class_get_candidate(ctx, holder))?;
    let ty = crate::type_analysis_class_fields::class_declared_field_type(ctx, &class, property)?;
    type_kind(&ty)
}

/// How a selected kind is admitted at each access (`emit_owner_proof`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Proof {
    /// A declaration selects the kind: the receiver test and the owner
    /// brand test run at each access.
    Brand,
    /// The facts prove every receiver value an owner of the kind
    /// (R-TA-SITE, R-TA-KIND): no owner test.
    Owner,
    /// R-TA-SITE-NULLISH: every receiver value is an owner of the kind,
    /// `null` or `undefined`. The receiver test alone: on a heap pointer it
    /// is the owner; `null` and `undefined` take the site's runtime exit,
    /// whose `[[Get]]` / `[[Set]]` throws the TypeError (7.1.18 ToObject).
    OwnerOrNullish,
    /// R-TA-VIEW: every receiver value is an owner of the kind or a
    /// `subarray` view of one whose owner the facts keep attached and
    /// fixed (wpfacts `ta_view_elements`), never `null` or `undefined`.
    /// No receiver test; the element base is selected by representation
    /// (`emit_cell_data_base`).
    OwnerOrView,
    /// R-TA-SITE-NULLISH-VIEW: every receiver value is such an owner or
    /// view, `null` or `undefined`. The receiver test as `OwnerOrNullish`
    /// (`null` and `undefined` take the site's runtime exit, which throws);
    /// on a heap pointer the element base as `OwnerOrView`.
    OwnerOrViewOrNullish,
}

impl Proof {
    /// The facts prove every receiver value that is an object a typed array
    /// of the kind (an owner, or a view of one): its `[[Get]]` / `[[Set]]`
    /// of an integer index is TypedArrayGetElement / TypedArraySetElement,
    /// which run no user code and walk no prototype. A declaration
    /// (`Proof::Brand`) proves nothing.
    fn facts(self) -> bool {
        !matches!(self, Proof::Brand)
    }

    /// The receiver may be a view: the element base is selected by
    /// representation (`emit_cell_data_base`).
    pub(crate) fn view(self) -> bool {
        matches!(self, Proof::OwnerOrView | Proof::OwnerOrViewOrNullish)
    }

    /// The receiver may be `null` or `undefined`: the receiver test runs
    /// (`emit_owner_proof`).
    pub(crate) fn nullish(self) -> bool {
        matches!(self, Proof::OwnerOrNullish | Proof::OwnerOrViewOrNullish)
    }
}

/// The `ta_elements` bit of a site whose receiver may also be `null` or
/// `undefined` (wpfacts `ta_elements::NULLISH`).
const SITE_NULLISH: u8 = 0x80;

/// R-TA-SITE: the owner kind the facts prove for every receiver value of
/// element site `element_offset` (wpfacts `ta_elements`; never a BigInt
/// kind), never `null` or `undefined`. Offset 0 names no site.
pub(crate) fn site_kind(ctx: &FnCtx<'_>, element_offset: u32) -> Option<u8> {
    match site_proof(ctx, element_offset)? {
        (kind, Proof::Owner | Proof::OwnerOrView) => Some(kind),
        _ => None,
    }
}

/// The sites this module's emitters take from another tier. R-TA-SITE-DECL:
/// the site's proof replaces the declaration-selected tier of a binding
/// declared a typed array (`ta_element_read`, the HIR's declared-byte
/// spellings); a `PutValueSet` store of a proven site takes the element
/// store (`proxy_reflect`). An owner site, a view site, and
/// R-TA-SITE-NULLISH-VIEW: a view site whose receiver may also be `null` or
/// `undefined` (each emitter runs `emit_owner_proof`'s receiver test, and
/// the nullish receiver takes the emitter's runtime exit, which throws). An
/// owner-or-nullish site stays with the other tier.
pub(crate) fn taken_site_kind(ctx: &FnCtx<'_>, element_offset: u32) -> Option<u8> {
    match site_proof(ctx, element_offset)? {
        (kind, Proof::Owner | Proof::OwnerOrView | Proof::OwnerOrViewOrNullish) => Some(kind),
        _ => None,
    }
}

/// R-TA-HOLD-NULLISH: the kind of a site whose receiver values are owners of
/// it (or R-TA-VIEW views), or also `null` / `undefined` (R-TA-SITE-NULLISH,
/// R-TA-SITE-NULLISH-VIEW). `ta_hold` holds such a binding: a non-cell's hold
/// is length 0, so a nullish receiver takes the site's exit at its access,
/// which throws the TypeError.
pub(crate) fn hold_site_kind(ctx: &FnCtx<'_>, element_offset: u32) -> Option<u8> {
    site_proof(ctx, element_offset).map(|(kind, _)| kind)
}

/// R-TA-SITE and R-TA-SITE-NULLISH: the site's kind and how its receiver is
/// admitted. Only the emitters of this module take a nullish site: each one
/// runs `emit_owner_proof`'s receiver test.
fn site_proof(ctx: &FnCtx<'_>, element_offset: u32) -> Option<(u8, Proof)> {
    if element_offset == 0
        || ctx.disable_buffer_fast_path
        || ctx.wpfacts_off
        || super::typed_feedback_emission_enabled()
    {
        return None;
    }
    let fact = *ctx.wpfacts.ta_elements.get(&element_offset)?;
    let kind = fact & !SITE_NULLISH;
    let nullish = fact & SITE_NULLISH != 0;
    let view = ctx.wpfacts.ta_view_elements.contains(&element_offset);
    let proof = match (nullish, view) {
        (false, false) => Proof::Owner,
        (true, false) => Proof::OwnerOrNullish,
        (false, true) => Proof::OwnerOrView,
        (true, true) if view_nullish_sabotaged() => Proof::OwnerOrView,
        (true, true) => Proof::OwnerOrViewOrNullish,
    };
    (!is_bigint(kind)).then_some((kind, proof))
}

/// Negative control, verify builds only (`PERRY_VERIFY_FACTS=1`):
/// `PERRY_TA_VIEW_NULLISH_SABOTAGE=1` drops the receiver test of an
/// R-TA-SITE-NULLISH-VIEW site, so a `null` / `undefined` receiver reaches
/// the witness (`held_extent::verify`) and the run exits 86.
fn view_nullish_sabotaged() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::verify_facts::enabled()
        && *ON.get_or_init(|| std::env::var("PERRY_TA_VIEW_NULLISH_SABOTAGE").as_deref() == Ok("1"))
}

/// The kind selecting this lowering and whether the facts prove it (no owner
/// tests). A fact selects first; a declaration keeps its owner tests unless
/// the fact agrees.
fn selected_kind(ctx: &FnCtx<'_>, object: &Expr, element_offset: u32) -> Option<(u8, Proof)> {
    if ctx.disable_buffer_fast_path {
        return None;
    }
    match object {
        Expr::PropertyGet { .. } => {
            if let Some(site) = site_proof(ctx, element_offset) {
                return Some(site);
            }
            if let Some(kind) = super::wpfacts_access::ta_field_kind(ctx, object) {
                return Some((kind, Proof::Owner));
            }
            declared_kind(ctx, object).map(|kind| (kind, Proof::Brand))
        }
        // A binding read: only where no declaration-selected tier owns the
        // receiver (`ta_element_read` with its loop proofs, tracked views).
        // A binding the declaration names but that tier refuses (reassigned,
        // nullable) takes the site's fact.
        Expr::LocalGet(id) => {
            if ctx.wpfacts_off {
                return None;
            }
            // A proven owner needs no view tracking: the arm reads the cell's
            // live length and storage at each access (R-TA-SITE). It also
            // takes a declared binding's site (R-TA-SITE-DECL): the facts'
            // single path replaces the declaration's checked tier.
            if let Some(site) = site_proof(ctx, element_offset) {
                return Some(site);
            }
            if super::ta_element_read::receiver_kind(ctx, object).is_some() {
                return None;
            }
            if ctx.receiver_descriptors.contains_buffer_view(id)
                || ctx.local_type_hint(id).and_then(type_kind).is_some()
                || ctx.module_global_proven_types.contains_key(id)
            {
                return None;
            }
            let kind = ctx.wpfacts.indexed_owners.get(id)?.kind;
            // The BigInt kinds have only the runtime exit here: no gain.
            (!is_bigint(kind)).then_some((kind, Proof::Owner))
        }
        _ => site_proof(ctx, element_offset),
    }
}

/// A STORE through a binding whose declared type names a typed array.
/// `selected_kind` leaves that binding to `ta_element_read`, which owns its
/// reads but has no store arm, so the store fell to the generic polymorphic
/// `[[Set]]`. The site's fact (R-TA-SITE) selects this lowering for it.
fn binding_store_kind(ctx: &FnCtx<'_>, object: &Expr, element_offset: u32) -> Option<(u8, Proof)> {
    if !matches!(object, Expr::LocalGet(_))
        || ctx.wpfacts_off
        || super::ta_element_read::receiver_kind(ctx, object).is_none()
    {
        return None;
    }
    site_proof(ctx, element_offset)
}

/// The kind a binding read `id[..]` at `element_offset` lowers with here
/// (`selected_kind`), when its inline arm exists (no BigInt kind).
pub(crate) fn binding_kind(ctx: &FnCtx<'_>, id: u32, element_offset: u32) -> Option<u8> {
    let (kind, _) = selected_kind(ctx, &Expr::LocalGet(id), element_offset)?;
    (!is_bigint(kind)).then_some(kind)
}

/// A typed receiver admitted once at the entry of a call-free loop copy
/// (`stmt/loops/nopoll_clone.rs`): its live length and element base. Inside
/// that copy nothing can detach, resize, move or rebind it (no call), so
/// both hold for every element read the copy makes.
#[derive(Clone, Debug)]
pub(crate) struct HoistedOwner {
    pub kind: u8,
    pub len: String,
    pub data: String,
    /// R-NOPOLL-RANGE: the copy's counter whose every value, at every read
    /// `owner[counter]` of the copy, the entry test proved an integer in
    /// `[0, len)`. Such a read emits no bounds test.
    pub ranged: Option<u32>,
}

/// Admit `boxed` as a cell of exactly `kind` (emitted even for a proven
/// kind: at entry the binding may not be read on this path) or branch to
/// `miss`; then load its length and element base once. R-TA-VIEW: the
/// header decides (`byte_cell::resolve`): an owner of the kind, or a
/// non-tracking view of the kind whose owner is a plain, attached,
/// non-resizable owner that no other agent can write (its owner's storage
/// plus its offset): the copy's reads are plain, so LLVM may vectorize them;
/// anything else runs the whole loop generic.
pub(crate) fn emit_hoisted_owner(
    ctx: &mut FnCtx<'_>,
    boxed: &str,
    kind: u8,
    miss: &str,
) -> HoistedOwner {
    let brand = [super::byte_cell::brand_for_kind(kind)];
    let brands: &[u8] = if kind == KIND_UINT8 {
        &super::u8_buffer_read::U8_BRANDS
    } else {
        &brand
    };
    let access =
        super::byte_cell::resolve(ctx, boxed, brands, super::byte_cell::Owners::Unshared, miss);
    HoistedOwner {
        kind,
        len: access.len,
        data: access.data,
        ranged: None,
    }
}

/// The receiver the enclosing call-free loop copy admitted at its entry
/// (`nopoll_typed`) for a read `id[index]` of `kind`, and whether that read
/// is the counter read the copy's entry test proved in range
/// (R-NOPOLL-RANGE).
fn hoisted_for(
    ctx: &FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    kind: u8,
) -> (Option<HoistedOwner>, bool) {
    let hoisted = match object {
        Expr::LocalGet(id) => ctx.nopoll_typed.get(id).filter(|h| h.kind == kind).cloned(),
        _ => None,
    };
    let in_range = match (&hoisted, index) {
        (Some(h), Expr::LocalGet(key)) => h.ranged == Some(*key),
        _ => false,
    };
    (hoisted, in_range)
}

/// R-TA-HOLD, R-TA-RESOLVE-ONCE: the held length/base slots of a PROVEN
/// site's binding.
fn held_for(ctx: &FnCtx<'_>, object: &Expr, kind: u8, proven: Proof) -> Option<(String, String)> {
    // The held slots belong to the binding (R-TA-HOLD-NULLISH: a `null` or
    // `undefined` value holds length 0, so every access takes the exit).
    if !proven.facts() {
        return None;
    }
    match object {
        Expr::LocalGet(id) => super::ta_resolve::slots(ctx, *id, kind)
            .or_else(|| super::ta_hold::live_slots(ctx, *id, kind)),
        _ => None,
    }
}

/// R-TA-HOLD at a read-modify-write (`x[k]++`, `x[k] op= v`,
/// `x[k] = x[k] op v`): the held slots of the site's binding, as a read or a
/// store of it takes them. `update_kind` gives a site a view may reach
/// `Proof::Brand`, which holds nothing. `PERRY_TA_HOLD_RMW=0`: the header
/// path at every such site, and `x[k]++` is no hold site (A/B arm).
pub(crate) fn rmw_held(
    ctx: &FnCtx<'_>,
    object: &Expr,
    kind: u8,
    proven: Proof,
) -> Option<(String, String)> {
    if !super::ta_hold::rmw_enabled() {
        return None;
    }
    held_for(ctx, object, kind, proven)
}

/// R-TA-INBOUNDS: the site's key lies inside a length every receiver value
/// keeps for its whole life, so the access needs no bounds test and no exit.
/// The receiver is a binding whose every value is a proven owner
/// (`Proof::Owner`) of fixed length `L` (`FactsIndexedOwner::fixed_len`,
/// rule TA-LEN: never detached, never resized), and the key at every copy
/// is an integer in `[lo, hi]` (`index_key::key_interval`) with `lo >= 0`
/// and `hi < L`. A nullish receiver never qualifies (its length 0 must
/// still be tested). Check mode keeps the test as a witness that aborts.
fn fixed_in_bounds(ctx: &FnCtx<'_>, object: &Expr, element_offset: u32, proven: Proof) -> bool {
    let mode = inbounds_mode();
    if proven != Proof::Owner || mode == LaneMode::Off {
        return false;
    }
    let Expr::LocalGet(id) = object else {
        return false;
    };
    let Some(len) = ctx.wpfacts.indexed_owners.get(id).and_then(|o| o.fixed_len) else {
        return false;
    };
    let Some((lo, hi)) = super::index_key::key_interval(ctx, element_offset) else {
        return false;
    };
    lo >= 0 && (hi < i64::from(len) || mode == LaneMode::Sabotage)
}

/// R-TA-LEN-CONST: what is fixed about every value of the receiver, a
/// binding whose site is a proven owner's.
fn fixed_for(ctx: &FnCtx<'_>, object: &Expr, kind: u8, proven: Proof) -> Option<FixedOwner> {
    match object {
        Expr::LocalGet(id) if proven == Proof::Owner => super::fixed_owner::of(ctx, *id, kind),
        _ => None,
    }
}

/// ON by default: TA-LEN sees every detach (a `.buffer` read, the `buffer`
/// getter called as a value, R-GETTER-VALUE; a view handed to a byte
/// stream's `enqueue` / BYOB `read` / `respondWithNewView`, R-DETACH-VIEW;
/// a transfer, a transfer list however it is iterated, an escape; a view born
/// in a body that runs per call site has its own run's buffer).
/// `PERRY_TA_INBOUNDS=0` turns it off (A/B). Negative control
/// `PERRY_TA_INBOUNDS=sabotage`: any non-negative key counts as in bounds, so
/// the out-of-bounds fixture must go red.
fn inbounds_mode() -> LaneMode {
    static MODE: std::sync::OnceLock<LaneMode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("PERRY_TA_INBOUNDS").as_deref() {
        Ok("0") | Ok("off") => LaneMode::Off,
        Ok("sabotage") => LaneMode::Sabotage,
        _ => LaneMode::On,
    })
}

/// R-TA-OOB-QUIET: the miss of an access whose receiver the facts prove an
/// owner of the kind (`Proof::Owner`: never `null`, `undefined`, a view or
/// another object, so no receiver test is emitted) and whose key is proven an
/// integer Number in `[0, 2^31)` (`integer_index`) has one cause: the key is
/// not below the live length (a detached owner has length 0). For that key
/// the TypedArray `[[Get]]` (TypedArrayGetElement) returns `undefined`, and
/// `[[Set]]` of a Number (TypedArraySetElement: ToNumber of a Number, then
/// nothing; `[[Set]]` returns true, so strict mode does not throw) does
/// nothing. Neither walks the prototype chain, runs code or allocates, so the
/// miss is emitted inline and makes no call: a loop whose only calls were
/// these exits is call-free (`bounded_poll`). Check mode keeps the exit (its
/// witnesses run there); `PERRY_TA_OOB_QUIET=0` keeps it too (A/B).
///
/// R-TA-KEY-EXACT: the same holds for every key the inline test decides
/// exactly ([`Lane::exact`]). A Number key is a canonical numeric string, so
/// one that names no element (fractional, negative, NaN, infinite, at or past
/// the length) names nothing at all: `undefined`, or no store.
fn quiet_miss(kind: u8, proven: Proof, key: &Lane, integer_index: bool) -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on = *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_TA_OOB_QUIET").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    });
    on && proven == Proof::Owner
        && (integer_index || key.exact())
        && !is_bigint(kind)
        && !crate::verify_facts::enabled()
}

/// `undefined` as a double literal.
fn undefined_literal() -> String {
    crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
}

/// `ToNumber(undefined)`: the canonical quiet NaN.
const NAN_LITERAL: &str = "0x7FF8000000000000";

/// R-TA-INBOUNDS: the key of an in-bounds site as an i64 index. Check mode
/// first tests it against the live length `len` and aborts on a miss.
fn emit_inbounds_index(ctx: &mut FnCtx<'_>, key: &Lane, len: Option<&str>) -> String {
    if crate::verify_facts::enabled() {
        if let Some(len) = len {
            witness_inbounds(ctx, key, len);
        }
    }
    in_range_index(ctx.block(), key)
}

fn witness_inbounds(ctx: &mut FnCtx<'_>, key: &Lane, len: &str) {
    crate::verify_facts::covered(
        crate::verify_facts::Fact::ExactExtent,
        || serde_json::json!({ "in_bounds": true }),
    );
    let (_, ok) = emit_index_below(ctx, len, key, false);
    crate::verify_facts::tick(ctx);
    let miss = ctx.new_block("tael.inbounds.verify_miss");
    let next = ctx.new_block("tael.inbounds.admitted");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    ctx.block().cond_br(&ok, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = crate::verify_facts::site_arg(
        ctx,
        "an element key outside the fixed length",
        crate::verify_facts::Fact::ExactExtent,
        &[],
    );
    let key = key.number(ctx);
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, &key)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}

/// The integer element kinds: every element is an exact int32 or uint32.
fn is_int_kind(kind: u8) -> bool {
    matches!(kind, 0..=5 | KIND_UINT8_CLAMPED)
}

/// A key or store value as this module lowered it. `Num`: a JS value
/// (double or NaN-boxed). `Int`: R-TA-INT-LANE, the value's exact int32 (an
/// i32 register): the inline arm uses it as it is, and only the runtime exit
/// converts it to a Number ([`Lane::number`], emitted in the cold block), so
/// no double copy of the int is live on the hot path.
#[derive(Clone, Debug)]
pub(crate) enum Lane {
    Num(String),
    Int(String),
    /// INTSUM1 R-EXACT-SUM: an exact integer key past int32 (an i64 of an
    /// exact chain, `|k| < 2^53`); keys only.
    Wide(String),
    /// R-U8-ARITH (store values only): `(v, nan, miss)`, the Number `v`, or
    /// when `nan` what `miss` names (`u8_arith::Miss`: NaN, or `undefined`
    /// for a read no operator converted).
    U8(String, String, super::u8_arith::Miss),
    /// R-KEY-INTEGRAL (keys only): a Number the facts prove an integer,
    /// finite, of any magnitude ([`integral_key`]); the double itself.
    Integral(String),
    /// R-TA-KEY-EXACT (keys only): any Number ([`exact_key`]); the double
    /// itself. Its bounds test converts through an i64.
    Number(String),
    /// R-IOM-KEY (keys only): `(v: i64, miss: i1)`, the integer `v`, or NaN
    /// when `miss` (`int_or_miss::nan_key`).
    Pair(String, String),
}

impl Lane {
    /// The inline bounds test of this key fails only for a key that names no
    /// element of an owner.
    fn exact(&self) -> bool {
        exact_keys()
            && matches!(
                self,
                Lane::Int(_) | Lane::Wide(_) | Lane::Number(_) | Lane::Pair(..)
            )
    }

    /// The value itself (a Number, or `undefined` for a bare lane read that
    /// missed), emitted in the current block.
    pub(crate) fn number(&self, ctx: &mut FnCtx<'_>) -> String {
        match self {
            Lane::Num(v) | Lane::Integral(v) | Lane::Number(v) => v.clone(),
            Lane::Int(i) => ctx.block().sitofp(I32, i, DOUBLE),
            Lane::Wide(k) => ctx.block().sitofp(I64, k, DOUBLE),
            Lane::U8(v, nan, miss) => super::u8_arith::to_value(ctx.block(), v, nan, *miss),
            Lane::Pair(v, miss) => super::int_or_miss::nan_key_number(ctx.block(), v, miss),
        }
    }
}

/// `PERRY_TA_INT_LANE=0` keeps keys and store values as doubles (A/B knob).
fn int_lane_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_TA_INT_LANE").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// R-TA-INT-LANE, key: `index` is an exact int32 at every evaluation
/// (`i32_temps::exact`: an int literal, a canonical i32 local, a range-proven
/// expression, a selection of those) and has an i32 chain here. The bounds
/// test is then one unsigned compare of the int (a negative key fails it and
/// takes the exit, where `a[-1]` is a named property), with no
/// `fptosi`/`sitofp`/`fcmp` round trip.
fn int_key(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    int_lane_enabled()
        && super::can_lower_expr_as_i32_in_current_region(ctx, index)
        && super::i32_temps::exact(ctx, index)
}

/// R-TA-INT-LANE, value: an exact int32 (as [`int_key`]) stored into an
/// integer kind 0-5. ToInt8/16/32 and ToUint8/16/32 of an int32 are its low
/// bits, so the store is a `trunc` (or the int itself), with no Number
/// admission. Uint8Clamped and the float kinds keep the Number lane. The
/// assignment's value is `sitofp` of the int, so the value must not be -0
/// ([`never_negative_zero`]), which an int32 cannot carry.
fn int_value(ctx: &FnCtx<'_>, kind: u8, value: &Expr) -> bool {
    matches!(kind, 0..=5) && int_key(ctx, value) && never_negative_zero(ctx, value)
}

/// `e`'s Number is never -0 (syntactic; `false` is the safe answer).
pub(super) fn never_negative_zero(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::Integer(_) => true,
        // A canonical i32 local, or a local whose every read is `sitofp` of
        // its signed i32 slot (`literals_vars` LocalGet: the slot read wins
        // unless an f64 accumulator slot or a receiver box redirects it).
        Expr::LocalGet(id) => {
            matches!(ctx.local_slot_reps.get(id), Some(crate::expr::SlotRep::I32))
                || (ctx.i32_counter_slots.contains_key(id)
                    && !ctx.unsigned_i32_locals.contains(id)
                    && !ctx.numeric_accumulator_f64_slots.contains_key(id)
                    && ctx.receiver_descriptors.rooted_box_slot(*id).is_none())
        }
        // ToInt32 / ToUint32 results are never -0.
        Expr::Binary { op, .. }
            if matches!(
                op,
                BinaryOp::BitAnd
                    | BinaryOp::BitOr
                    | BinaryOp::BitXor
                    | BinaryOp::Shl
                    | BinaryOp::Shr
                    | BinaryOp::UShr
            ) =>
        {
            true
        }
        // -0 + -0 is the only -0 sum; -0 - (+0) the only -0 difference.
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } => never_negative_zero(ctx, left) || never_negative_zero(ctx, right),
        Expr::Binary {
            op: BinaryOp::Sub,
            left,
            ..
        } => never_negative_zero(ctx, left),
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => never_negative_zero(ctx, then_expr) && never_negative_zero(ctx, else_expr),
        Expr::MathMin(_) | Expr::MathMax(_) => {
            perry_hir::walker::all_expr_children(e, |child| never_negative_zero(ctx, child))
        }
        // An integer-kind element (an exact int32 here, so the inline lane).
        Expr::IndexGet {
            object,
            index,
            element_offset,
            ..
        } => read_i32_is_lowerable(ctx, object, index, *element_offset),
        _ => false,
    }
}

/// INTSUM1 R-EXACT-SUM, key: `index` is an exact integer chain past int32
/// (`exact::sum_bits`, at most 53 bits) where [`int_key`] does not hold. The
/// bounds test is one unsigned i64 compare; a miss takes the exit with
/// `sitofp` of the key, the exact Number.
fn wide_key(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    int_lane_enabled()
        && !int_key(ctx, index)
        && (super::i32_fast_path::exact::wide_bits(ctx, index).is_some()
            || super::int_or_miss::clear_key(ctx, index))
}

/// `PERRY_TA_KEY_INTEGRAL=0` keeps an integral key on the Number path (A/B).
/// The lane needs a native 64-bit integer: an ILP32 machine target would
/// compare an i64 pair, which costs more than the int32 round trip.
fn integral_lane_enabled(triple: &str) -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_TA_KEY_INTEGRAL").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    }) && has_i64_registers(triple)
}

fn has_i64_registers(triple: &str) -> bool {
    ["x86_64", "aarch64", "arm64", "riscv64", "wasm"]
        .iter()
        .any(|arch| triple.starts_with(arch))
}

/// `PERRY_TA_KEY_EXACT=0`: a Number key converts through an i32, and its miss
/// is the runtime's to answer (A/B).
fn exact_keys() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_TA_KEY_EXACT").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// R-TA-KEY-EXACT: `index` is a Number wherever it is evaluated. It names an
/// element exactly when it converts to an i64 and back unchanged and that
/// integer is unsigned-below the length: every length is far below 2^63, and
/// `-0` is index 0. An i32 would send an index at or past 2^31 to the
/// runtime, and LLVM folds the i64 trip of an integer computed as an i64 up
/// to 2^53, which it cannot do through an i32.
fn exact_key(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    exact_keys()
        && has_i64_registers(ctx.target_triple)
        && super::ta_element_read::key_is_number(ctx, index)
}

/// R-KEY-INTEGRAL: the local whose value `index` is (a read, or `x++` /
/// `++x`, whose result is one of the binding's values or ToNumeric of one),
/// when the facts prove every value of that binding an integer Number
/// (`ElisionFacts::integral_inputs`: an interval, whose bounds may be past
/// ±2^53; so finite, never NaN) and neither [`int_key`] nor [`wide_key`]
/// holds. Such a key is a valid integer index exactly when its saturating
/// `i64` is unsigned-below the length (TypedArray IsValidIntegerIndex): a
/// negative integer becomes a huge unsigned value and one at or past 2^63
/// saturates, both above every length (at most 2^32 - 1); `-0` is index 0.
/// No conversion back and no float compare is needed.
fn integral_key(ctx: &FnCtx<'_>, index: &Expr) -> Option<u32> {
    let id = match index {
        Expr::LocalGet(id) => *id,
        Expr::Update { id, .. } => *id,
        _ => return None,
    };
    (integral_lane_enabled(ctx.target_triple)
        && !ctx.wpfacts_off
        && ctx.facts_number_locals.contains(&id)
        && ctx.wpfacts.integral_inputs.contains(&id)
        && !integer_key(ctx, index))
    .then_some(id)
}

/// The lowered Number key `value` of `index` in its lane: R-KEY-INTEGRAL
/// where [`integral_key`] holds (check mode tests the claim here, where it
/// is consumed), else the Number lane.
///
/// R-KEY-I32-SOURCE: where that double is itself `sitofp` of an i32 (the
/// `x++` of a binding that lives in an i32 slot in this region: the integer
/// copy of a counted loop), the key is that i32. Nothing converts, and the
/// binding's double stays unused: an i64 conversion of it would be one LLVM
/// cannot fold back (`cvttsd2si` is opaque), so it would keep the int ->
/// double -> int trip alive at every access. The value is exact by
/// construction; no fact is consumed.
fn number_key(ctx: &mut FnCtx<'_>, index: &Expr, value: String) -> Lane {
    let Some(id) = integral_key(ctx, index) else {
        return if exact_key(ctx, index) {
            Lane::Number(value)
        } else {
            Lane::Num(value)
        };
    };
    if int_lane_enabled() {
        let blocks = ctx.func.blocks();
        if let Some(int) = blocks
            .iter()
            .rev()
            .find_map(|b| b.signed_i32_source(&value))
        {
            return Lane::Int(int);
        }
    }
    crate::verify_facts::consumed(
        crate::verify_facts::Fact::IntegralInput,
        || serde_json::json!({ "local": id }),
    );
    crate::facts_consumed::used();
    if crate::verify_facts::enabled() {
        // An integer, finite: `floor(x) == x` (false for NaN) below infinity.
        // `-0` passes: an interval may hold a `-0` no use observes, and the
        // key reads it as index 0.
        let blk = ctx.block();
        let floor = blk.call(DOUBLE, "llvm.floor.f64", &[(DOUBLE, &value)]);
        let whole = blk.fcmp("oeq", &floor, &value);
        let magnitude = blk.call(DOUBLE, "llvm.fabs.f64", &[(DOUBLE, &value)]);
        let finite = blk.fcmp("olt", &magnitude, "0x7FF0000000000000");
        let ok = blk.and(I1, &whole, &finite);
        crate::verify_facts::tick(ctx);
        let miss = ctx.new_cold_block("tael.integral.verify_miss");
        let next = ctx.new_block("tael.integral.admitted");
        let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
        ctx.block().cond_br(&ok, &next_l, &miss_l);
        ctx.current_block = miss;
        crate::verify_facts::integral_checked(id);
        let site = crate::verify_facts::site_arg(
            ctx,
            &format!("integral key local {id}"),
            crate::verify_facts::Fact::IntegralInput,
            &[],
        );
        let _ = crate::verify_facts::check(
            ctx,
            I32,
            "perry_wpfacts_check_miss",
            &[(DOUBLE, &value)],
            &site,
        );
        ctx.block().unreachable();
        ctx.current_block = next;
    }
    Lane::Integral(value)
}

/// R-KEY-INTEGRAL: the integer of an integral Number as an i64 whose
/// unsigned order against a length decides the bounds test. An exact
/// conversion inside the i64 range; outside it x86-64's `cvttsd2si` gives
/// `i64::MIN` and the saturating conversion `i64::MIN` / `i64::MAX`; every
/// such result, like every negative integer, is unsigned-above every array
/// length (at most 2^32 - 1), so the bounds test misses.
fn emit_integral_index(ctx: &mut FnCtx<'_>, key: &str) -> String {
    let x86 = ctx.target_triple.starts_with("x86_64");
    let blk = ctx.block();
    if x86 {
        let lane = blk.fresh_reg();
        blk.emit_raw(format!(
            "{lane} = insertelement <2 x double> poison, double {key}, i64 0"
        ));
        blk.call(I64, "llvm.x86.sse2.cvttsd2si64", &[("<2 x double>", &lane)])
    } else {
        blk.call(I64, "llvm.fptosi.sat.i64.f64", &[(DOUBLE, key)])
    }
}

/// Whether `index` is lowered as an integer ([`int_key`], [`wide_key`]) or as
/// one with a miss bit ([`nan_key`]).
fn integer_key(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    int_key(ctx, index) || wide_key(ctx, index) || nan_key(ctx, index)
}

/// R-IOM-KEY where [`exact_key`] may answer a miss inline.
fn nan_key(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    int_lane_enabled()
        && exact_keys()
        && has_i64_registers(ctx.target_triple)
        && super::int_or_miss::nan_key(ctx, index)
}

/// Lowers `index` in the form [`int_key`] / [`wide_key`] chose (`int`: one
/// of them holds).
fn lower_key(ctx: &mut FnCtx<'_>, index: &Expr, int: bool) -> Result<Lane> {
    if !int {
        let value = super::lower_expr(ctx, index)?;
        return Ok(if exact_key(ctx, index) {
            Lane::Number(value)
        } else {
            Lane::Num(value)
        });
    }
    if int_key(ctx, index) {
        return Ok(Lane::Int(super::lower_expr_as_i32(ctx, index)?));
    }
    // R-INT-OR-MISS: a counter inside its loop, a node that is no miss.
    if let Some(k) = super::int_or_miss::try_lower_clear_key(ctx, index)? {
        return Ok(Lane::Wide(k));
    }
    if nan_key(ctx, index) {
        let (v, miss) = super::int_or_miss::lower_nan_key(ctx, index)?;
        return Ok(Lane::Pair(v, miss));
    }
    match super::i32_fast_path::exact::try_lower_i64(ctx, index, "ta-key")? {
        Some(k) => Ok(Lane::Wide(k)),
        None => Ok(Lane::Num(super::lower_expr(ctx, index)?)),
    }
}

/// Lowers the object (rooted) and the key (in its [`int_key`] form), in
/// that order, and runs `body` over the re-read object and the key. An int
/// key holds no reference, so only the object is rooted across it.
fn with_receiver_and_key<'f, R>(
    ctx: &mut FnCtx<'f>,
    object: &Expr,
    index: &Expr,
    body: impl FnOnce(&mut FnCtx<'f>, &str, &Lane) -> Result<R>,
) -> Result<R> {
    if integer_key(ctx, index) {
        crate::rooting::with_operands_rooted_across(
            ctx,
            &[object],
            &[index],
            |ctx| lower_key(ctx, index, true),
            |ctx, values, key| body(ctx, &values[0], &key),
        )
    } else {
        crate::rooting::with_operands_rooted(ctx, &[object, index], |ctx, values| {
            let key = number_key(ctx, index, values[1].clone());
            body(ctx, &values[0], &key)
        })
    }
}

/// Negative control for the codegen tests: `PERRY_TA_INT_SABOTAGE=<rule>`
/// drops that rule's guard (`r1`, `r2`: the bounds test of the fused arm;
/// `r4`: the copy's entry range test), so the IR tests must go red.
pub(crate) fn sabotaged(rule: &str) -> bool {
    #[cfg(test)]
    {
        std::env::var("PERRY_TA_INT_SABOTAGE").ok().as_deref() == Some(rule)
    }
    #[cfg(not(test))]
    {
        let _ = rule;
        false
    }
}

fn key_is_element_candidate(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    !matches!(
        index,
        Expr::String(_) | Expr::WtfString(_) | Expr::SymbolFor(_) | Expr::WellKnownSymbol(_)
    ) && !crate::type_analysis::is_string_expr(ctx, index)
        && !super::compare::is_proven_symbol_expr(ctx, index)
}

/// `o.f[i]` with a declared typed-array `f`.
pub(crate) fn try_lower_read(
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
    Ok(try_lower_read_want(ctx, object, index, element_offset, want)?.map(|read| read.num))
}

/// Can [`try_lower_read_want`] lower this read? (Pure; R-OOB-NAN.)
pub(crate) fn read_applies(
    ctx: &FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
) -> bool {
    selected_kind(ctx, object, element_offset).is_some_and(|(kind, _)| !is_bigint(kind))
        && key_is_element_candidate(ctx, index)
}

/// [`try_lower_read`] in any [`Want`] form.
pub(crate) fn try_lower_read_want(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
    want: Want,
) -> Result<Option<NumberRead>> {
    let Some((kind, proven)) = selected_kind(ctx, object, element_offset) else {
        return Ok(None);
    };
    if !key_is_element_candidate(ctx, index) {
        return Ok(None);
    }
    let integer_index = super::index_get::numeric_index_has_integer_array_index_proof(ctx, index);
    let (hoisted, in_range) = hoisted_for(ctx, object, index, kind);
    let held = held_for(ctx, object, kind, proven);
    let in_bounds = fixed_in_bounds(ctx, object, element_offset, proven);
    let fixed = fixed_for(ctx, object, kind, proven);
    with_receiver_and_key(ctx, object, index, |ctx, boxed, key| {
        let value = emit_read(
            ctx,
            boxed,
            key,
            kind,
            integer_index,
            want,
            proven,
            hoisted.as_ref(),
            in_range,
            in_bounds,
            held.clone(),
            fixed,
        );
        ctx.record_lowered_value(
            "TypedArrayGet",
            None,
            "TypedArrayGet.declared_kind_inline",
            &crate::native_value::LoweredValue::js_value(value.num.clone()),
            None,
            None,
            None,
            false,
            false,
            vec![format!("kind={kind}"), proof_note(proven).to_string()],
        );
        Ok(Some(value))
    })
}

/// `o.f[i] = v` with a declared typed-array `f`. Returns the assignment value.
pub(crate) fn try_lower_store<'f>(
    ctx: &mut FnCtx<'f>,
    object: &Expr,
    index: &Expr,
    value: &Expr,
    element_offset: u32,
    strict: bool,
    value_discarded: bool,
) -> Result<Option<String>> {
    let Some((kind, proven)) = selected_kind(ctx, object, element_offset)
        .or_else(|| binding_store_kind(ctx, object, element_offset))
    else {
        return Ok(None);
    };
    if !key_is_element_candidate(ctx, index) {
        return Ok(None);
    }
    let integer_index = super::index_get::numeric_index_has_integer_array_index_proof(ctx, index);
    let held = held_for(ctx, object, kind, proven);
    let in_bounds = fixed_in_bounds(ctx, object, element_offset, proven);
    let fixed = fixed_for(ctx, object, kind, proven);
    let key_int = integer_key(ctx, index);
    // R-TA-INT-LANE: an exact int32 value into kinds 0-5. Else
    // R-TA-STORE-LANE: a discarded value whose ToInt32 the element takes.
    let value_int = int_value(ctx, kind, value);
    // R-U8-ARITH: integer element arithmetic in the `i32` lane (a proven
    // owner, or R-TA-VIEW an owner or a view: both store by
    // TypedArraySetElement; R-TA-SITE-NULLISH-VIEW: `null` / `undefined`
    // take the exit, the complete `[[Set]]`, which throws).
    let u8_lane = !value_int
        && matches!(
            proven,
            Proof::Owner | Proof::OwnerOrView | Proof::OwnerOrViewOrNullish
        )
        && super::u8_arith::store_applies(ctx, kind, value);
    // Its miss arm, for a statement (`u8_arith::MissArm`).
    let miss_arm = u8_lane && value_discarded && super::u8_arith::miss_arm_applies(ctx, value);
    let lane = !value_int
        && !u8_lane
        && value_discarded
        && (integer_index || key_int || crate::type_analysis::is_numeric_expr(ctx, index))
        && store_lane_admitted(ctx, value, kind, proven);
    // An element read as the key is `undefined` where it misses: the name of
    // an ordinary property, which gets the value itself. The exit evaluates
    // the value again for it.
    let key_may_miss =
        lane && !key_int && super::oob_nan::element_read_may_be_undefined(ctx, index);
    let lane = lane && (!key_may_miss || evaluates_again(ctx, value));
    let number = !value_int && !lane && super::dispatch::math_operand_is_proven_number(ctx, value);
    // Object, key, value in order. An int key holds no reference, so it is
    // lowered inside the window with the value; a Number key is rooted
    // across the value like the object.
    let (rooted, across): (Vec<&Expr>, Vec<&Expr>) = if key_int {
        (vec![object], vec![index, value])
    } else {
        (vec![object, index], vec![value])
    };
    crate::rooting::with_operands_rooted_across_reread(
        ctx,
        &rooted,
        &across,
        |ctx| {
            let key = if key_int {
                Some(lower_key(ctx, index, true)?)
            } else {
                None
            };
            // Both int forms store the i32's low bits (Uint8Clamped: the
            // lane's exact value, clamped); the Number the exit and the
            // assignment get is `sitofp` of it, made only where it is used.
            let mut miss = None;
            let stored = if u8_lane {
                if miss_arm {
                    miss = Some(super::u8_arith::miss_arm_begin(ctx, value));
                }
                let lowered = super::u8_arith::lower_store_value(ctx, value, value_discarded);
                super::u8_arith::miss_arm_end(ctx);
                let (v, nan) = lowered?;
                Lane::U8(v, nan, super::u8_arith::miss_of(ctx, value))
            } else if value_int || lane {
                Lane::Int(lower_store_lane(ctx, value)?)
            } else {
                Lane::Num(super::lower_expr(ctx, value)?)
            };
            Ok((key, stored, miss))
        },
        |ctx, values, (key, stored, miss), reread| {
            if ctx.block().is_terminated() {
                return Ok(Some(match stored {
                    Lane::Num(v) => v,
                    Lane::Int(_)
                    | Lane::Wide(_)
                    | Lane::U8(..)
                    | Lane::Integral(_)
                    | Lane::Number(_)
                    | Lane::Pair(..) => undefined_literal(),
                }));
            }
            let key = match key {
                Some(key) => key,
                None => number_key(ctx, index, values[1].clone()),
            };
            // Read again after the value: evaluating it may collect.
            let exact = |ctx: &mut FnCtx<'f>| -> Result<(String, String)> {
                let exact = super::lower_expr(ctx, value)?;
                Ok((reread(ctx)?.swap_remove(0), exact))
            };
            // Dead (and dropped) when the assignment's value is discarded.
            let stored = emit_store(
                ctx,
                &values[0],
                &key,
                &stored,
                number,
                kind,
                integer_index,
                in_bounds,
                strict,
                proven,
                held.clone(),
                (lane && key_may_miss).then_some(&exact),
                fixed,
            )?;
            // R-U8-ARITH miss arm: a read of the value that missed left the
            // statement's value in `slot`; the statement's own `[[Set]]`
            // stores it, with the receiver and key evaluated above, and
            // joins the hot path here.
            if let Some(arm) = miss {
                let end = ctx.new_block("u8.miss.end");
                let end_l = ctx.block_label(end);
                ctx.block().br(&end_l);
                ctx.current_block = arm.block;
                super::u8_arith::miss_arm_same_depth(ctx, &arm);
                #[cfg(test)]
                if super::u8_arith::INJECT_RAW_CALL.with(|c| c.get()) {
                    ctx.block().emit_raw("  call void @js_gc_collect()");
                }
                // Receiver and key as the operand group holds them, re-read
                // here: the exit ran calls, and the hot path's re-read does
                // not dominate this block. An int key is a register (no
                // reference), lowered before the value.
                let again = reread(ctx)?;
                let cold_key = if key_int {
                    key.number(ctx)
                } else {
                    again[1].clone()
                };
                let missed = ctx.block().load(DOUBLE, &arm.slot);
                // A may-detach call: `LlBlock::call` refreshes the holds.
                ctx.block().call(
                    DOUBLE,
                    "js_dyn_index_set_strict",
                    &[
                        (DOUBLE, &again[0]),
                        (DOUBLE, &cold_key),
                        (DOUBLE, &missed),
                        (I32, if strict { "1" } else { "0" }),
                    ],
                );
                ctx.block().br(&end_l);
                ctx.current_block = end;
                super::u8_arith::miss_arm_same_depth(ctx, &arm);
                // Behind the join nothing of the hot statement is in scope:
                // its value is discarded (`miss_arm` asks for that).
                return Ok(Some(undefined_literal()));
            }
            ctx.record_lowered_value(
                "TypedArraySet",
                None,
                "TypedArraySet.declared_kind_inline",
                &crate::native_value::LoweredValue::js_value(stored.clone()),
                None,
                None,
                None,
                false,
                false,
                vec![
                    format!("kind={kind}"),
                    proof_note(proven).to_string(),
                    format!("key_int={key_int}"),
                    format!("value_int={value_int}"),
                ],
            );
            Ok(Some(stored))
        },
    )
}

/// R-TA-STORE-LANE: whether an element store whose value is discarded takes
/// the value as an i32 lane (`lower_expr_as_i32`, which is ToInt32 of the
/// value: the region i32 chain contract) and stores the element from it,
/// with no Number test and no double round trip.
///
/// Exact by the element conversions (ECMA-262 7.1.6-7.1.11): ToIntN and
/// ToUintN for N <= 32 are the value truncated modulo 2^N, and 2^N divides
/// 2^32, so each equals the same conversion of ToInt32 of the value
/// (`undefined` and NaN give 0 both ways). ToUint8Clamp (7.1.12) is not
/// modular: the lane is admitted for Uint8Clamped only when the chain bounds
/// the exact value below 2^31, where ToInt32 is the value itself or the value
/// is NaN (0 both ways). The float and BigInt kinds keep the Number store.
///
/// Only a facts-proven owner (`Proof::Owner`, `OwnerOrView` whose view is a
/// typed array of the kind too, or `OwnerOrNullish`, whose nullish receiver
/// throws in the runtime exit) and a key proven a Number
/// (the caller: an integer-index proof or `is_numeric_expr`). A Number key
/// is a canonical numeric index (7.1.21: ToString of a Number round-trips),
/// so the exit is reached only with an index that is out of range,
/// fractional, negative, NaN or infinite, or on a detached owner, where the
/// typed array's `[[Set]]` (10.4.5.5, TypedArraySetElement) stores nothing
/// after ToNumber, which a Number answers with no effect; so the exit may
/// take the lane's Number. A key that may be a string or a symbol at run time
/// is refused: its exit stores an ordinary property, which must get the
/// value itself, not ToInt32 of it. A brand-checked
/// receiver keeps the Number path: its exit may store the value into any
/// object. The assignment's own value is not the lane, so only a discarded
/// one is admitted.
fn store_lane_admitted(ctx: &FnCtx<'_>, value: &Expr, kind: u8, proven: Proof) -> bool {
    if is_bigint(kind) || matches!(kind, 6 | 7 | KIND_FLOAT16) {
        return false;
    }
    let mode = store_lane_mode();
    if !proven.facts() || mode == LaneMode::Off {
        return false;
    }
    // R-INT-ADD: a tree over element reads is a lane too: `undefined` and NaN
    // store 0 in every integer kind, Uint8Clamped included.
    match super::i32_fast_path::region_i32_chain_bits(ctx, value)
        .or_else(|| super::int_or_miss::toint32_value_bits(ctx, value))
    {
        Some(bits) => kind != KIND_UINT8_CLAMPED || bits <= 31 || mode == LaneMode::Sabotage,
        None => false,
    }
}

/// The lane of a value [`store_lane_admitted`] (or `int_value`) admits.
fn lower_store_lane(ctx: &mut FnCtx<'_>, value: &Expr) -> Result<String> {
    if super::i32_fast_path::region_i32_chain_bits(ctx, value).is_none()
        && super::int_or_miss::toint32_value_bits(ctx, value).is_some()
    {
        return super::int_or_miss::lower_toint32_operand(ctx, value);
    }
    super::lower_expr_as_i32(ctx, value)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LaneMode {
    On,
    Off,
    Sabotage,
}

/// `PERRY_TA_STORE_LANE=0` keeps every element store on the Number path (A/B).
/// Negative control `PERRY_TA_STORE_LANE=sabotage`: Uint8Clamped takes any
/// chain and stores its low byte (no clamp), so the parity fixture differs.
fn store_lane_mode() -> LaneMode {
    static MODE: std::sync::OnceLock<LaneMode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("PERRY_TA_STORE_LANE").as_deref() {
        Ok("0") | Ok("off") => LaneMode::Off,
        Ok("sabotage") => LaneMode::Sabotage,
        _ => LaneMode::On,
    })
}

/// `e`, evaluated a second time with nothing in between, gives the same
/// value and does nothing a program can see: Numbers, arithmetic on them, and
/// elements of proven typed arrays.
fn evaluates_again(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::Integer(_) | Expr::Number(_) => true,
        Expr::LocalGet(_) => crate::type_analysis::is_numeric_expr(ctx, e),
        Expr::Binary { .. } => {
            perry_hir::walker::all_expr_children(e, |child| evaluates_again(ctx, child))
        }
        Expr::IndexGet {
            object,
            index,
            element_offset,
            ..
        }
        | Expr::Uint8ArrayGet {
            array: object,
            index,
            element_offset,
            ..
        }
        | Expr::BufferIndexGet {
            buffer: object,
            index,
            element_offset,
            ..
        } => {
            matches!(object.as_ref(), Expr::LocalGet(_))
                && selected_kind(ctx, object, *element_offset).is_some_and(|(_, p)| p.facts())
                && evaluates_again(ctx, index)
        }
        _ => false,
    }
}

fn proof_note(proven: Proof) -> &'static str {
    match proven {
        Proof::Owner => "proof=facts_owner_kind",
        Proof::OwnerOrNullish => "proof=facts_owner_kind_or_nullish",
        Proof::OwnerOrView => "proof=facts_owner_or_view_kind",
        Proof::OwnerOrViewOrNullish => "proof=facts_owner_or_view_kind_or_nullish",
        Proof::Brand => "proof=owner_brand_header",
    }
}

/// Steps 1 and 2 of the module docs. Leaves the current block on the passing
/// edge and returns the receiver's biased address (`receiver_range`): every
/// cell field is addressed from it with the handle floor folded into the
/// displacement.
///
/// `Proof::Owner` (wpfacts F6, `wpfacts_access::ta_field_kind`, R-TA-SITE):
/// the value is a stable owner of exactly this kind, so neither test is
/// emitted; the bounds test that follows still runs. `Proof::OwnerOrNullish`
/// (R-TA-SITE-NULLISH): step 1 alone; a heap pointer is such an owner.
/// `Proof::OwnerOrView` (R-TA-VIEW): neither test, as `Proof::Owner`; the
/// caller selects the element base by representation.
/// `Proof::OwnerOrViewOrNullish` (R-TA-SITE-NULLISH-VIEW): step 1 alone, as
/// `Proof::OwnerOrNullish`; a heap pointer is such an owner or view.
fn emit_owner_proof(
    ctx: &mut FnCtx<'_>,
    boxed: &str,
    kind: u8,
    miss: &str,
    proven: Proof,
) -> String {
    use super::receiver_range::{emit_field_ptr, emit_fused_receiver_test};
    if matches!(proven, Proof::Owner | Proof::OwnerOrView) {
        // PERRY_VERIFY_FACTS=1: the one witness of the whole admission
        // (`held_extent::verify`, `byte_cell::resolve`): an owner of the
        // site's brands, or at a view site a non-tracking view over a plain,
        // attached, non-resizable, non-shared owner of them.
        super::held_extent::verify(ctx, boxed, kind, proven, None);
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(boxed);
        return emit_fused_receiver_test(blk, &bits).biased;
    }
    if proven.nullish() {
        let owner = ctx.new_block("tael.owner");
        let owner_l = ctx.block_label(owner);
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(boxed);
        let receiver = emit_fused_receiver_test(blk, &bits);
        blk.cond_br(&receiver.is_object_pointer, &owner_l, miss);
        ctx.current_block = owner;
        // PERRY_VERIFY_FACTS=1: past the receiver test the value must be an
        // owner of the site's brands, or at a view site such a view
        // (`held_extent::verify`).
        super::held_extent::verify(ctx, boxed, kind, proven, None);
        return receiver.biased;
    }
    let header = ctx.new_block("tael.header");
    let owner = ctx.new_block("tael.owner");
    let header_l = ctx.block_label(header);
    let owner_l = ctx.block_label(owner);
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(boxed);
    let receiver = emit_fused_receiver_test(blk, &bits);
    blk.cond_br(&receiver.is_object_pointer, &header_l, miss);
    ctx.current_block = header;
    let blk = ctx.block();
    let biased = receiver.biased;
    // The type byte alone: an owner of exactly this kind. A view sets
    // `BYTES_TYPE_VIEW`; a detached owner has length 0 (`clear_owner_extent`),
    // so the bounds test sends it to the exit; owners are never resizable
    // (only an ArrayBuffer owner is, and its typed arrays are views).
    let type_ptr = emit_field_ptr(blk, &biased, -(crate::runtime_abi::GC_HEADER_SIZE as i64));
    let type_byte = blk.load(I8, &type_ptr);
    let brands: &[u8] = if kind == KIND_UINT8 {
        &super::u8_buffer_read::U8_BRANDS
    } else {
        &[]
    };
    let own = if brands.is_empty() {
        let brand = super::byte_cell::brand_for_kind(kind);
        #[cfg(test)]
        let brand = sabotaged_brand(brand);
        blk.icmp_eq(I8, &type_byte, &(brand as i8).to_string())
    } else {
        let mut any = "false".to_string();
        for brand in brands {
            let hit = blk.icmp_eq(I8, &type_byte, &(*brand as i8).to_string());
            any = blk.or(I1, &any, &hit);
        }
        any
    };
    blk.cond_br(&own, &owner_l, miss);
    ctx.current_block = owner;
    biased
}

/// The low byte of the header's `_reserved` flags (`OUT_OF_LINE`).
fn emit_flags(blk: &mut crate::block::LlBlock, biased: &str) -> String {
    let ptr = super::receiver_range::emit_field_ptr(
        blk,
        biased,
        2 - crate::runtime_abi::GC_HEADER_SIZE as i64,
    );
    blk.load(I8, &ptr)
}

/// Negative control: `PERRY_TYPED_ELEMENT_SABOTAGE=brand` makes the proof
/// admit a brand off by one kind, so the IR tests must go red.
#[cfg(test)]
fn sabotaged_brand(brand: u8) -> u8 {
    if std::env::var("PERRY_TYPED_ELEMENT_SABOTAGE")
        .ok()
        .as_deref()
        == Some("brand")
    {
        brand ^ 2
    } else {
        brand
    }
}

/// The address every field of a proven owner is read from: the same value an
/// element access of it computes ([`emit_owner_proof`]), so that one read of
/// a header field serves both.
pub(crate) fn owner_address(blk: &mut crate::block::LlBlock, boxed: &str) -> String {
    let bits = blk.bitcast_double_to_i64(boxed);
    super::receiver_range::emit_fused_receiver_test(blk, &bits).biased
}

/// The receiver's live length (`BYTES_LEN`).
pub(crate) fn emit_live_len(ctx: &mut FnCtx<'_>, biased: &str) -> String {
    let len_ptr = super::receiver_range::emit_field_ptr(
        ctx.block(),
        biased,
        crate::runtime_abi::BYTES_LEN as i64,
    );
    ctx.block().load(I32, &len_ptr)
}

/// Step 3: the key as an exact integer below the live length. Returns the
/// index as i64 and the condition (to be combined by the caller).
fn emit_index(
    ctx: &mut FnCtx<'_>,
    biased: &str,
    key: &Lane,
    integer_index: bool,
) -> (String, String) {
    let len_ptr = super::receiver_range::emit_field_ptr(
        ctx.block(),
        biased,
        crate::runtime_abi::BYTES_LEN as i64,
    );
    let len = ctx.block().load(I32, &len_ptr);
    emit_index_below(ctx, &len, key, integer_index)
}

/// [`emit_index`], or against the length every receiver value keeps.
fn emit_index_of(
    ctx: &mut FnCtx<'_>,
    biased: &str,
    key: &Lane,
    integer_index: bool,
    fixed: Option<FixedOwner>,
) -> (String, String) {
    match fixed {
        Some(fixed) => emit_index_below(ctx, &fixed.len.to_string(), key, integer_index),
        None => emit_index(ctx, biased, key, integer_index),
    }
}

/// Step 3 against a length already loaded.
fn emit_index_below(
    ctx: &mut FnCtx<'_>,
    len: &str,
    key: &Lane,
    integer_index: bool,
) -> (String, String) {
    let blk = ctx.block();
    let key = match key {
        Lane::Int(index) => {
            // R-TA-INT-LANE: an exact int32; unsigned, a negative key is
            // above every length.
            let ok = blk.icmp_ult(I32, index, len);
            let wide = blk.zext(I32, index, I64);
            return (wide, ok);
        }
        Lane::Wide(k) => {
            // INTSUM1: an exact integer; unsigned, a negative key is above
            // every length.
            let len = blk.zext(I32, len, I64);
            let ok = blk.icmp_ult(I64, k, &len);
            return (k.clone(), ok);
        }
        Lane::Pair(k, miss) => {
            // R-IOM-KEY: unsigned, a negative key is above every length.
            let len = blk.zext(I32, len, I64);
            let below = blk.icmp_ult(I64, k, &len);
            let hit = blk.xor(I1, miss, "true");
            let ok = blk.and(I1, &below, &hit);
            return (k.clone(), ok);
        }
        // A proven index in `[0, 2^31)` keeps the one int32 conversion.
        Lane::Integral(key) if !integer_index => {
            // R-KEY-INTEGRAL: unsigned, a negative or saturated key is
            // above every length.
            let k = emit_integral_index(ctx, key);
            let blk = ctx.block();
            let len = blk.zext(I32, len, I64);
            let ok = blk.icmp_ult(I64, &k, &len);
            return (k, ok);
        }
        Lane::Number(key) if !integer_index => {
            // Out of the i64 range or NaN, `fptosi` is poison; frozen, it is
            // some i64 that cannot convert back to the key.
            let converted = blk.fptosi(DOUBLE, key, I64);
            let index = blk.freeze(I64, &converted);
            let back = blk.sitofp(I64, &index, DOUBLE);
            let exact = blk.fcmp("oeq", &back, key);
            let len = blk.zext(I32, len, I64);
            let below = blk.icmp_ult(I64, &index, &len);
            let ok = blk.and(I1, &exact, &below);
            return (index, ok);
        }
        Lane::Num(key) | Lane::Integral(key) | Lane::Number(key) => key,
        Lane::U8(..) => unreachable!("a key is never an R-U8-ARITH lane"),
    };
    let converted = blk.fptosi(DOUBLE, key, I32);
    let (index, exact) = if integer_index {
        (converted, "true".to_string())
    } else {
        // Out of range or NaN, `fptosi` is poison; frozen, it is some i32 that
        // cannot convert back to the key, so the round trip rejects it.
        let index = blk.freeze(I32, &converted);
        let back = blk.sitofp(I32, &index, DOUBLE);
        let exact = blk.fcmp("oeq", &back, key);
        (index, exact)
    };
    let in_bounds = blk.icmp_ult(I32, &index, len);
    let ok = blk.and(I1, &exact, &in_bounds);
    let wide = blk.zext(I32, &index, I64);
    (wide, ok)
}

/// `PERRY_CHECK_CONTRACTS=1` while compiling (the contract-check build, see
/// `perry-runtime` `entry_contracts`): every admitted access first asks the
/// runtime (`js_typed_element_contract`) whether it agrees, and aborts when it
/// does not. Reads only, never collects.
fn emit_contract_witness(ctx: &mut FnCtx<'_>, boxed: &str, kind: u8, index: &str) {
    if crate::codegen::helpers::check_contracts() {
        ctx.block().call_gc_leaf(
            I32,
            "js_typed_element_contract",
            &[(DOUBLE, boxed), (I32, &kind.to_string()), (I64, index)],
        );
    }
}

/// The element address. Bounds already hold (length >= 1), so the store word
/// at `BYTES_STORE` lies inside the allocation and is read unconditionally.
fn emit_element_address(ctx: &mut FnCtx<'_>, biased: &str, index: &str, kind: u8) -> String {
    let data = emit_data_base(ctx.block(), biased);
    emit_address_from(ctx.block(), &data, index, kind)
}

/// [`emit_element_address`], with the place of the elements known.
fn emit_element_address_of(
    ctx: &mut FnCtx<'_>,
    biased: &str,
    index: &str,
    kind: u8,
    fixed: Option<FixedOwner>,
) -> String {
    match fixed.and_then(|f| f.native) {
        Some(native) => {
            let data = super::fixed_owner::data_base(ctx.block(), biased, native);
            emit_address_from(ctx.block(), &data, index, kind)
        }
        None => emit_element_address(ctx, biased, index, kind),
    }
}

/// The element base: out-of-line storage or the inline words after the
/// store word. Needs length >= 1 (see [`emit_element_address`]).
pub(crate) fn emit_data_base(blk: &mut crate::block::LlBlock, biased: &str) -> String {
    let store = crate::runtime_abi::BYTES_STORE as i64;
    let slot = super::receiver_range::emit_field_ptr(blk, biased, store);
    let external = blk.load(I64, &slot);
    let base = blk.add(
        I64,
        biased,
        &(super::receiver_range::HANDLE_FLOOR as i64 + store).to_string(),
    );
    let flags = emit_flags(blk, biased);
    let flag = blk.and(I8, &flags, &OUT_OF_LINE_FLAG.to_string());
    let out_of_line = blk.icmp_ne(I8, &flag, "0");
    blk.select(I1, &out_of_line, I64, &external, &base)
}

/// R-TA-VIEW: the element base of a proven cell that is an owner or a view
/// (`Proof::OwnerOrView`), by its header: an owner's storage (`emit_data_base`), or
/// for a view (`BYTES_TYPE_VIEW`) its owner's storage plus its fixed byte
/// offset (`BYTES_AUX`; perry-runtime buffer/store.rs `data`). A view links
/// its owner or its property bag, whose fixed first slot holds the owner
/// boxed (`BYTES_VIEW_BAG_OWNER`); the hop is straight-line (as
/// `byte_cell::resolve`). Needs length >= 1. No call, no safepoint: the
/// address is used before anything can move the owner.
fn emit_cell_data_base(ctx: &mut FnCtx<'_>, biased: &str) -> String {
    use super::receiver_range::emit_field_ptr;
    let owner = ctx.new_block("tael.cell.owner");
    let view = ctx.new_block("tael.cell.view");
    let join = ctx.new_block("tael.cell.data");
    let owner_l = ctx.block_label(owner);
    let view_l = ctx.block_label(view);
    let join_l = ctx.block_label(join);
    let blk = ctx.block();
    let type_ptr = emit_field_ptr(blk, biased, -(crate::runtime_abi::GC_HEADER_SIZE as i64));
    let type_byte = blk.load(I8, &type_ptr);
    let bit = blk.and(
        I8,
        &type_byte,
        &(crate::runtime_abi::BYTES_TYPE_VIEW as i8).to_string(),
    );
    let is_view = blk.icmp_ne(I8, &bit, "0");
    blk.cond_br(&is_view, &view_l, &owner_l);
    ctx.current_block = owner;
    let own = emit_data_base(ctx.block(), biased);
    let owner_end = ctx.block().label.clone();
    ctx.block().br(&join_l);
    ctx.current_block = view;
    let blk = ctx.block();
    let link_ptr = emit_field_ptr(blk, biased, crate::runtime_abi::BYTES_LINK as i64);
    let link = blk.load(I64, &link_ptr);
    let linked_word = super::byte_cell::header_word(blk, &link);
    let linked_type = blk.and(I64, &linked_word, "255");
    let bagged = crate::target_layout::emit_object_has_meta_word(blk, I64, &linked_type);
    let bag_slot = blk.add(
        I64,
        &link,
        &crate::runtime_abi::BYTES_VIEW_BAG_OWNER.to_string(),
    );
    let link_addr = blk.ptrtoint(&link_ptr, I64);
    let owner_addr = blk.select(I1, &bagged, I64, &bag_slot, &link_addr);
    let owner_ptr = blk.inttoptr(I64, &owner_addr);
    let owner_bits = blk.load(I64, &owner_ptr);
    let owner_raw = blk.and(I64, &owner_bits, crate::nanbox::POINTER_MASK_I64);
    let owner_biased = blk.sub(I64, &owner_raw, super::receiver_range::HANDLE_FLOOR_LITERAL);
    let base = emit_data_base(blk, &owner_biased);
    let offset_ptr = emit_field_ptr(blk, biased, crate::runtime_abi::BYTES_AUX as i64);
    let offset = blk.load(I32, &offset_ptr);
    let offset = blk.zext(I32, &offset, I64);
    let at = blk.add(I64, &base, &offset);
    let view_end = ctx.block().label.clone();
    ctx.block().br(&join_l);
    ctx.current_block = join;
    ctx.block()
        .phi(I64, &[(&own, &owner_end), (&at, &view_end)])
}

fn emit_address_from(blk: &mut crate::block::LlBlock, data: &str, index: &str, kind: u8) -> String {
    let offset = blk.shl(I64, index, &width_shift(kind).to_string());
    let addr = blk.add(I64, data, &offset);
    blk.inttoptr(I64, &addr)
}

fn emit_read(
    ctx: &mut FnCtx<'_>,
    boxed: &str,
    key: &Lane,
    kind: u8,
    integer_index: bool,
    want: Want,
    proven: Proof,
    hoisted: Option<&HoistedOwner>,
    in_range: bool,
    in_bounds: bool,
    held: Option<(String, String)>,
    fixed: Option<FixedOwner>,
) -> NumberRead {
    let slow = ctx.new_cold_block("tael.get.slow");
    let done = ctx.new_block("tael.get.done");
    let slow_l = ctx.block_label(slow);
    let done_l = ctx.block_label(done);
    let mut incoming = Vec::new();
    if !is_bigint(kind) {
        let admit = Admit {
            kind,
            integer_index,
            proven,
            hoisted,
            in_range,
            drop_bounds: false,
            in_bounds,
            held,
            fixed,
        };
        let ptr = emit_admitted_address(ctx, boxed, key, &admit, &slow_l);
        let value = super::ta_element_read::emit_element(ctx.block(), LaneMem::Plain, &ptr, kind);
        if !is_float_kind(kind) {
            if let Some(slot) = super::int_twin::wanted(ctx) {
                let word = emit_int_lane(ctx.block(), &ptr, kind, I32, LaneMem::Plain);
                ctx.block().store(I32, &word, &slot);
            }
        }
        incoming.push((value, ctx.block().label.clone()));
        ctx.block().br(&done_l);
    } else {
        ctx.block().br(&slow_l);
    }
    ctx.current_block = slow;
    let quiet = quiet_miss(kind, proven, key, integer_index);
    let fallback = if quiet {
        // R-TA-OOB-QUIET: the key is past the end.
        undefined_literal()
    } else {
        let _fallback_decision = crate::fallback_diag::decision(
            "typed element guard declined; complete dynamic indexed semantics required",
            "receiver brand/index/value admissibility",
        );
        let key = key.number(ctx);
        ctx.block().call(
            DOUBLE,
            "js_dyn_index_get",
            &[(DOUBLE, boxed), (DOUBLE, &key)],
        )
    };
    // The hot arm (when there is one) is the element itself: a Number.
    let mut raws = incoming.clone();
    let mut exotics: Vec<(String, String)> = incoming
        .iter()
        .map(|(_, l)| ("false".to_owned(), l.clone()))
        .collect();
    let fallback_raw = fallback.clone();
    let (fallback, fallback_exotic) = match want {
        Want::NumberRead if quiet => (NAN_LITERAL.to_owned(), "false".to_owned()),
        Want::NumberRead => super::ta_element_read::cold_number_read(ctx, &fallback),
        Want::Number if quiet => (NAN_LITERAL.to_owned(), "false".to_owned()),
        Want::Number => (
            ctx.block()
                .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &fallback)]),
            "false".to_owned(),
        ),
        Want::Value => (fallback, "false".to_owned()),
    };
    let slow_end = ctx.block().label.clone();
    incoming.push((fallback, slow_end.clone()));
    raws.push((fallback_raw, slow_end.clone()));
    exotics.push((fallback_exotic, slow_end));
    ctx.block().br(&done_l);
    ctx.current_block = done;
    let phi = |ctx: &mut FnCtx<'_>, ty, arms: &[(String, String)]| {
        let arms: Vec<(&str, &str)> = arms.iter().map(|(v, l)| (v.as_str(), l.as_str())).collect();
        ctx.block().phi(ty, &arms)
    };
    let num = phi(ctx, DOUBLE, &incoming);
    if want != Want::NumberRead {
        return NumberRead {
            raw: num.clone(),
            num,
            exotic: "false".to_owned(),
        };
    }
    let raw = phi(ctx, DOUBLE, &raws);
    let exotic = phi(ctx, I1, &exotics);
    NumberRead { num, raw, exotic }
}

/// How one element read is admitted inline.
struct Admit<'h> {
    kind: u8,
    integer_index: bool,
    proven: Proof,
    hoisted: Option<&'h HoistedOwner>,
    /// The copy's entry test proved the key in range (R-NOPOLL-RANGE).
    in_range: bool,
    /// Negative control only (`sabotaged`): no bounds test.
    drop_bounds: bool,
    /// R-TA-INBOUNDS (`fixed_in_bounds`): the key lies inside the
    /// receiver's fixed length; no bounds test, no exit.
    in_bounds: bool,
    /// R-TA-HOLD: the binding's held length/base slots.
    held: Option<(String, String)>,
    /// R-TA-LEN-CONST: the length and place of every receiver value.
    fixed: Option<FixedOwner>,
}

/// Steps 1 to 3 of the module docs, or what a receiver hoisted by the
/// enclosing call-free copy still needs (the bounds test against its entry
/// length; nothing when the entry test proved the key in range). Branches to
/// `miss` unless the read is admitted, leaves the current block on the
/// admitted edge (`tael.get.load`) and returns the element address.
fn emit_admitted_address(
    ctx: &mut FnCtx<'_>,
    boxed: &str,
    key: &Lane,
    admit: &Admit<'_>,
    miss: &str,
) -> String {
    let load = ctx.new_block("tael.get.load");
    let load_l = ctx.block_label(load);
    let kind = admit.kind;
    if let Some(fixed) = admit.fixed {
        super::fixed_owner::verify(ctx, boxed, kind, fixed);
    }
    let (index, biased) = match admit.hoisted {
        Some(h) if admit.in_bounds => {
            let len = h.len.clone();
            let index = emit_inbounds_index(ctx, key, Some(&len));
            ctx.block().br(&load_l);
            (index, None)
        }
        Some(_) if admit.in_range || admit.drop_bounds => {
            // R-NOPOLL-RANGE: the key is the copy's counter, an exact integer
            // in `[0, len)` at every read of the copy (entry test).
            let wide = in_range_index(ctx.block(), key);
            ctx.block().br(&load_l);
            (wide, None)
        }
        Some(h) => {
            let (index, ok) = emit_index_below(ctx, &h.len, key, admit.integer_index);
            ctx.block().cond_br(&ok, &load_l, miss);
            (index, None)
        }
        None if admit.held.is_some() && admit.in_bounds => {
            super::held_extent::verify(ctx, boxed, kind, admit.proven, admit.held.as_ref());
            let (len_slot, _) = admit.held.as_ref().expect("held");
            let len = crate::verify_facts::enabled().then(|| ctx.block().load(I32, len_slot));
            let index = emit_inbounds_index(ctx, key, len.as_deref());
            ctx.block().br(&load_l);
            (index, None)
        }
        None if admit.held.is_some() => {
            super::held_extent::verify(ctx, boxed, kind, admit.proven, admit.held.as_ref());
            let (len_slot, _) = admit.held.as_ref().expect("held");
            let len = match admit.fixed {
                Some(fixed) => fixed.len.to_string(),
                None => ctx.block().load(I32, len_slot),
            };
            let (index, ok) = emit_index_below(ctx, &len, key, admit.integer_index);
            ctx.block().cond_br(&ok, &load_l, miss);
            (index, None)
        }
        None => {
            let biased = emit_owner_proof(ctx, boxed, kind, miss, admit.proven);
            if admit.in_bounds {
                let len = crate::verify_facts::enabled().then(|| emit_live_len(ctx, &biased));
                let index = emit_inbounds_index(ctx, key, len.as_deref());
                ctx.block().br(&load_l);
                (index, Some(biased))
            } else if admit.drop_bounds {
                let wide = in_range_index(ctx.block(), key);
                ctx.block().br(&load_l);
                (wide, Some(biased))
            } else {
                let (index, ok) =
                    emit_index_of(ctx, &biased, key, admit.integer_index, admit.fixed);
                ctx.block().cond_br(&ok, &load_l, miss);
                (index, Some(biased))
            }
        }
    };
    ctx.current_block = load;
    emit_contract_witness(ctx, boxed, kind, &index);
    match (&biased, admit.hoisted) {
        (Some(biased), _) if admit.proven.view() => {
            let data = emit_cell_data_base(ctx, biased);
            emit_address_from(ctx.block(), &data, &index, kind)
        }
        (Some(biased), _) => emit_element_address_of(ctx, biased, &index, kind, admit.fixed),
        (None, Some(h)) => emit_address_from(ctx.block(), &h.data, &index, kind),
        (None, None) => {
            let (_, data_slot) = admit.held.as_ref().expect("held");
            let data = ctx.block().load(I64, data_slot);
            emit_address_from(ctx.block(), &data, &index, kind)
        }
    }
}

/// A key already proven an integer in `[0, len)`, as the i64 index.
fn in_range_index(blk: &mut crate::block::LlBlock, key: &Lane) -> String {
    let index = match key {
        Lane::Int(index) => index.clone(),
        Lane::Wide(k) | Lane::Pair(k, _) => return k.clone(),
        Lane::Num(key) | Lane::Integral(key) | Lane::Number(key) => blk.fptosi(DOUBLE, key, I32),
        Lane::U8(..) => unreachable!("a key is never an R-U8-ARITH lane"),
    };
    blk.zext(I32, &index, I64)
}

/// An integer-kind element at `ptr`, sign- or zero-extended to `wide`
/// (`I32` or `I64`). A Uint32 element read as `I32` keeps its bits: ToInt32
/// of it is exactly those bits, and `>>> 0` reads them back unsigned.
fn emit_int_lane(
    blk: &mut crate::block::LlBlock,
    ptr: &str,
    kind: u8,
    wide: crate::types::LlvmType,
    mem: LaneMem,
) -> String {
    let ty = match width_shift(kind) {
        0 => I8,
        1 => I16,
        _ => I32,
    };
    let lane = super::byte_cell::lane_load(blk, mem, ty, ptr);
    if ty == wide {
        return lane;
    }
    if matches!(kind, 0 | 2 | 4) {
        blk.sext(ty, &lane, wide)
    } else {
        blk.zext(ty, &lane, wide)
    }
}

/// The receiver and the value of a store whose exit needs the value itself
/// ([`evaluates_again`]), emitted at the exit.
type ExactValue<'a, 'f> = dyn Fn(&mut FnCtx<'f>) -> Result<(String, String)> + 'a;

/// Returns the assignment's value. The exit can run program code (ToNumber of
/// an object, an inherited setter) that moves `value`, so past it the value is
/// the one the runtime kept, joined with the inline arm's unmoved one.
#[allow(clippy::too_many_arguments)]
fn emit_store<'f>(
    ctx: &mut FnCtx<'f>,
    boxed: &str,
    key: &Lane,
    value: &Lane,
    proven_number: bool,
    kind: u8,
    integer_index: bool,
    in_bounds: bool,
    strict: bool,
    proven: Proof,
    held: Option<(String, String)>,
    exact: Option<&ExactValue<'_, 'f>>,
    fixed: Option<FixedOwner>,
) -> Result<String> {
    let slow = ctx.new_cold_block("tael.set.slow");
    let done = ctx.new_block("tael.set.done");
    let slow_l = ctx.block_label(slow);
    let done_l = ctx.block_label(done);
    let mut quiet = false;
    let mut inline_end = None;
    let mut missed_end = None;
    if !is_bigint(kind) && kind != KIND_FLOAT16 {
        let store = ctx.new_block("tael.set.store");
        let store_l = ctx.block_label(store);
        if let Some(fixed) = fixed {
            super::fixed_owner::verify(ctx, boxed, kind, fixed);
        }
        let (biased, (index, ok)) = match &held {
            // R-TA-INBOUNDS (`fixed_in_bounds`).
            Some(h) if in_bounds => {
                super::held_extent::verify(ctx, boxed, kind, proven, Some(h));
                let len = crate::verify_facts::enabled().then(|| ctx.block().load(I32, &h.0));
                let index = emit_inbounds_index(ctx, key, len.as_deref());
                (None, (index, "true".to_string()))
            }
            None if in_bounds => {
                let biased = emit_owner_proof(ctx, boxed, kind, &slow_l, proven);
                let len = crate::verify_facts::enabled().then(|| emit_live_len(ctx, &biased));
                let index = emit_inbounds_index(ctx, key, len.as_deref());
                (Some(biased), (index, "true".to_string()))
            }
            Some(h) => {
                super::held_extent::verify(ctx, boxed, kind, proven, Some(h));
                let len = match fixed {
                    Some(fixed) => fixed.len.to_string(),
                    None => ctx.block().load(I32, &h.0),
                };
                (None, emit_index_below(ctx, &len, key, integer_index))
            }
            None => {
                let biased = emit_owner_proof(ctx, boxed, kind, &slow_l, proven);
                let admitted = emit_index_of(ctx, &biased, key, integer_index, fixed);
                (Some(biased), admitted)
            }
        };
        // Only a plain double is stored inline: ToNumber of anything else may
        // run user code, which the runtime orders before the index check.
        // An i32 lane (`store_lane_admitted`) is a Number already.
        let (number, clamped) = match value {
            // R-U8-ARITH: a lane value is a Number by construction, or the
            // `undefined` of a bare read that missed, whose ToNumber (NaN,
            // stored as 0) runs no code.
            Lane::Int(_)
            | Lane::Wide(_)
            | Lane::U8(..)
            | Lane::Integral(_)
            | Lane::Number(_)
            | Lane::Pair(..) => ("true".to_string(), None),
            // R-TA-STORE-NUMBER: a proven Number converts inline for every
            // value (ToInt32 below), so it never needs the exit.
            Lane::Num(_) if proven_number && is_modular_kind(kind) => ("true".to_string(), None),
            Lane::Num(value) => emit_number_lane_admit(ctx.block(), value, kind, !proven_number),
        };
        // R-TA-OOB-QUIET: a Number past the end is stored nowhere.
        let misses_quietly = exact.is_none() && quiet_miss(kind, proven, key, integer_index);
        quiet = number == "true" && misses_quietly;
        if misses_quietly && !quiet && key.exact() {
            // The value's test alone selects the exit, which converts it.
            let bounds = ctx.new_block("tael.set.bounds");
            let bounds_l = ctx.block_label(bounds);
            ctx.block().cond_br(&number, &bounds_l, &slow_l);
            ctx.current_block = bounds;
            ctx.block().cond_br(&ok, &store_l, &done_l);
            missed_end = Some(bounds_l);
        } else {
            let blk = ctx.block();
            let ok = blk.and(I1, &ok, &number);
            blk.cond_br(&ok, &store_l, &slow_l);
        }
        ctx.current_block = store;
        emit_contract_witness(ctx, boxed, kind, &index);
        let ptr = match (&biased, &held) {
            (Some(biased), _) if proven.view() => {
                let data = emit_cell_data_base(ctx, biased);
                emit_address_from(ctx.block(), &data, &index, kind)
            }
            (Some(biased), _) => emit_element_address_of(ctx, biased, &index, kind, fixed),
            (None, Some((_, data_slot))) => {
                let data = ctx.block().load(I64, data_slot);
                emit_address_from(ctx.block(), &data, &index, kind)
            }
            (None, None) => unreachable!(),
        };
        match value {
            Lane::Int(int) => emit_int_lane_store(ctx.block(), &ptr, int, kind),
            // ToIntN of the lane value: the low bits of its ToInt32 (a
            // wrapping kind, `u8_arith::store_applies`).
            Lane::U8(v, nan, _) => {
                let blk = ctx.block();
                let int = super::u8_arith::to_int32(blk, v, nan);
                emit_int_lane_store(blk, &ptr, &int, kind);
            }
            Lane::Wide(_) | Lane::Integral(_) | Lane::Number(_) | Lane::Pair(..) => {
                unreachable!("a store value is never a key lane")
            }
            Lane::Num(value) if proven_number && is_modular_kind(kind) => {
                let int = ctx.toint32_wrap(value);
                emit_int_lane_store(ctx.block(), &ptr, &int, kind);
            }
            Lane::Num(value) => emit_number_lane_store(ctx.block(), &ptr, value, kind, clamped),
        }
        inline_end = Some(ctx.block().label.clone());
        ctx.block().br(&done_l);
    } else {
        ctx.block().br(&slow_l);
    }
    ctx.current_block = slow;
    if quiet {
        ctx.block().br(&done_l);
        ctx.current_block = done;
        return Ok(value.number(ctx));
    }
    let _fallback_decision = crate::fallback_diag::decision(
        "typed element guard declined; complete dynamic indexed semantics required",
        "receiver brand/index/value admissibility",
    );
    let key = key.number(ctx);
    // A Number never moves; its lane converts again where it is used.
    let may_move = match value {
        Lane::Num(value) if !proven_number => Some(value),
        _ => None,
    };
    let (boxed, number) = match exact {
        Some(exact) => exact(ctx)?,
        None => (boxed.to_string(), value.number(ctx)),
    };
    let kept = ctx.block().call(
        DOUBLE,
        "js_dyn_index_set_strict",
        &[
            (DOUBLE, &boxed),
            (DOUBLE, &key),
            (DOUBLE, &number),
            (I32, if strict { "1" } else { "0" }),
        ],
    );
    let slow_end = ctx.block().label.clone();
    ctx.block().br(&done_l);
    ctx.current_block = done;
    Ok(match (may_move, inline_end) {
        (None, _) => value.number(ctx),
        // The inline edge takes the lane's own register, defined above both.
        (Some(value), Some(end)) => {
            let mut arms = vec![(value.as_str(), end.as_str()), (&kept, &slow_end)];
            arms.extend(missed_end.as_deref().map(|end| (value.as_str(), end)));
            ctx.block().phi(DOUBLE, &arms)
        }
        (Some(_), None) => kept,
    })
}

/// R-TA-KIND-UPDATE: the kind an element update `x[k]++` / `x[k]--` at
/// `element_offset` lowers with here, and whether the facts prove it. The
/// sources are the read/store ones: a facts-proven site or field
/// (`selected_kind`, `binding_store_kind`: R-TA-SITE / R-TA-KIND), else a
/// binding whose declaration names the kind (`ta_element_read`), admitted
/// by the owner brand test at each update. The BigInt kinds and Float16
/// have no inline arm and keep the generic update.
pub(crate) fn update_kind(
    ctx: &FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
) -> Option<(u8, Proof)> {
    if !key_is_element_candidate(ctx, index) {
        return None;
    }
    let (kind, proven) = selected_kind(ctx, object, element_offset)
        .or_else(|| binding_store_kind(ctx, object, element_offset))
        .or_else(|| {
            super::ta_element_read::receiver_kind(ctx, object).map(|kind| (kind, Proof::Brand))
        })?;
    // R-TA-VIEW: the update arm has no view address; a site a view may
    // reach keeps the owner tests (a view takes the runtime exit).
    let proven = match proven {
        Proof::OwnerOrView | Proof::OwnerOrViewOrNullish => Proof::Brand,
        p => p,
    };
    (!is_bigint(kind) && kind != KIND_FLOAT16).then_some((kind, proven))
}

/// R-TA-KIND-RMW: the operator of an element read-modify-write the inline
/// arm computes (`x[k] = x[k] op v`, `x[k] op= v`, and `x[k]++` / `x[k]--` as
/// `+ 1` / `- 1`). Every one is a Number operation once both operands are
/// Numbers; `**` is not here (a call).
pub(crate) fn rmw_op_admitted(op: BinaryOp) -> bool {
    !matches!(op, BinaryOp::Pow)
}

/// The right operand of an admitted read-modify-write, as a Number.
pub(crate) enum RmwRhs {
    /// An int32 constant (`x[k]++` steps by 1, `x[k] += 3`).
    Int(i32),
    /// Any Number (a canonical double, not a NaN-boxed value).
    Number(String),
}

/// The element an admitted read-modify-write loaded (`emit_rmw_load`).
pub(crate) struct RmwElem {
    /// The element address; valid until anything that can collect runs.
    pub(crate) ptr: String,
    /// Integer kinds: the element's lane at its width (`I8`/`I16`/`I32`).
    lane: Option<(crate::types::LlvmType, String)>,
    /// The element as a Number.
    pub(crate) old: String,
}

/// The new value of an admitted read-modify-write (`rmw_compute`).
pub(crate) struct RmwNew {
    /// `old op rhs` as a Number: the expression's value.
    pub(crate) new: String,
    /// The lane to store, when the integer lane computed it exactly; else the
    /// store converts `new` (ToIntN / ToUint8Clamp / fptrunc).
    lane: Option<String>,
}

fn lane_ty(kind: u8) -> crate::types::LlvmType {
    match width_shift(kind) {
        0 => I8,
        1 => I16,
        _ => I32,
    }
}

fn is_signed_int_kind(kind: u8) -> bool {
    matches!(kind, 0 | 2 | 4)
}

fn is_float_kind(kind: u8) -> bool {
    matches!(kind, 6 | 7)
}

/// `PERRY_TA_LANE_UPDATE=0` keeps the key of an element update a Number
/// (A/B arm of R-LANE-UPDATE).
fn lane_update_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_TA_LANE_UPDATE").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// R-LANE-UPDATE: how the key of an element update `x[k]++` is an integer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UpdateKey {
    /// An exact integer at every evaluation ([`int_key`] / [`wide_key`]).
    Int,
    /// Integer element arithmetic over reads that may miss
    /// (`u8_arith::key_applies`): the hot key is the lane's `i32`, and a
    /// read's miss exit finishes the update (`u8_arith::MissArm`).
    Tree,
}

/// R-LANE-UPDATE: the integer form of `index` as the key of an element
/// update, when it has one.
pub(crate) fn update_key(ctx: &FnCtx<'_>, index: &Expr) -> Option<UpdateKey> {
    if !lane_update_enabled() {
        return None;
    }
    if int_key(ctx, index) || wide_key(ctx, index) {
        return Some(UpdateKey::Int);
    }
    super::u8_arith::key_applies(ctx, index).then_some(UpdateKey::Tree)
}

/// R-LANE-UPDATE: an [`UpdateKey::Int`] key in its lane.
pub(crate) fn lower_update_key(ctx: &mut FnCtx<'_>, index: &Expr) -> Result<Lane> {
    lower_key(ctx, index, true)
}

/// R-TA-KIND-RMW, step 1: steps 1 to 3 of the module docs (the owner tests
/// as `proven` says, `emit_owner_proof`; the bounds test always), then ONE load of
/// the element at the kind's width. Branches to `miss` otherwise and leaves
/// the current block on the admitted path (block `label`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_rmw_load(
    ctx: &mut FnCtx<'_>,
    boxed: &str,
    key: &Lane,
    kind: u8,
    integer_index: bool,
    proven: Proof,
    held: Option<&(String, String)>,
    miss: &str,
    label: &str,
) -> RmwElem {
    debug_assert!(!is_bigint(kind) && kind != KIND_FLOAT16);
    let ptr = emit_rmw_address(
        ctx,
        boxed,
        key,
        kind,
        integer_index,
        proven,
        held,
        miss,
        label,
    );
    if is_float_kind(kind) {
        let old = super::ta_element_read::emit_element(ctx.block(), LaneMem::Plain, &ptr, kind);
        return RmwElem {
            ptr,
            lane: None,
            old,
        };
    }
    let ty = lane_ty(kind);
    let blk = ctx.block();
    let lane = blk.load(ty, &ptr);
    let old = if is_signed_int_kind(kind) {
        blk.sitofp(ty, &lane, DOUBLE)
    } else {
        blk.uitofp(ty, &lane, DOUBLE)
    };
    RmwElem {
        ptr,
        lane: Some((ty, lane)),
        old,
    }
}

/// The owner proof, the bounds test and the element address, branching to
/// `miss` when any test fails. `emit_rmw_load` uses it before the right
/// operand; a caller whose right operand can run code or collect calls it
/// again on the reloaded receiver before the store (the operand may have
/// detached, shrunk or moved the storage).
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_rmw_address(
    ctx: &mut FnCtx<'_>,
    boxed: &str,
    key: &Lane,
    kind: u8,
    integer_index: bool,
    proven: Proof,
    held: Option<&(String, String)>,
    miss: &str,
    label: &str,
) -> String {
    let hit = ctx.new_block(label);
    let hit_l = ctx.block_label(hit);
    if let Some((len_slot, data_slot)) = held {
        // R-TA-HOLD: the binding's held length and base (`rmw_held`).
        super::held_extent::verify(ctx, boxed, kind, proven, held);
        let len = ctx.block().load(I32, len_slot);
        let (index, ok) = emit_index_below(ctx, &len, key, integer_index);
        ctx.block().cond_br(&ok, &hit_l, miss);
        ctx.current_block = hit;
        emit_contract_witness(ctx, boxed, kind, &index);
        let data = ctx.block().load(I64, data_slot);
        return emit_address_from(ctx.block(), &data, &index, kind);
    }
    let biased = emit_owner_proof(ctx, boxed, kind, miss, proven);
    let (index, ok) = emit_index(ctx, &biased, key, integer_index);
    ctx.block().cond_br(&ok, &hit_l, miss);
    ctx.current_block = hit;
    emit_contract_witness(ctx, boxed, kind, &index);
    emit_element_address(ctx, &biased, &index, kind)
}

/// R-TA-KIND-RMW, step 2: `old op rhs` as a Number (the operators' own
/// Number semantics), and the lane to store where the integer lane gives it
/// exactly:
///
/// - `+` / `-` with an int32 constant: `old` is an integer in the kind's
///   range, so the sum is exact in i64; ToIntN / ToUintN of it is its low
///   bits, ToUint8Clamp of it saturates at 0 and 255;
/// - the bitwise operators: ToInt32 of an integer element is its lane
///   (sign- or zero-extended; a Uint32 lane's bits), the result is an int32
///   (`>>>`: a uint32) whose low bits, or clamp, are the element;
/// - everything else (a double right operand of `+ - * / %`, the float
///   kinds) is the double operation; the store converts it.
///
/// Pure arithmetic: opens blocks only for an exact ToInt32 of a double.
pub(crate) fn rmw_compute(
    ctx: &mut FnCtx<'_>,
    elem: &RmwElem,
    kind: u8,
    op: BinaryOp,
    rhs: &RmwRhs,
) -> RmwNew {
    let bitwise = matches!(
        op,
        BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr
            | BinaryOp::UShr
    );
    if bitwise {
        let l = match &elem.lane {
            Some((ty, lane)) if *ty == I32 => lane.clone(),
            Some((ty, lane)) if is_signed_int_kind(kind) => ctx.block().sext(*ty, lane, I32),
            Some((ty, lane)) => ctx.block().zext(*ty, lane, I32),
            None => ctx.toint32_wrap(&elem.old),
        };
        let r = match rhs {
            RmwRhs::Int(v) => v.to_string(),
            RmwRhs::Number(v) => ctx.toint32_wrap(v),
        };
        let blk = ctx.block();
        let (int, unsigned) = match op {
            BinaryOp::BitAnd => (blk.and(I32, &l, &r), false),
            BinaryOp::BitOr => (blk.or(I32, &l, &r), false),
            BinaryOp::BitXor => (blk.xor(I32, &l, &r), false),
            _ => {
                let shift = blk.and(I32, &r, "31");
                match op {
                    BinaryOp::Shl => (blk.shl(I32, &l, &shift), false),
                    BinaryOp::Shr => (blk.ashr(I32, &l, &shift), false),
                    _ => (blk.lshr(I32, &l, &shift), true),
                }
            }
        };
        let new = if unsigned {
            blk.uitofp(I32, &int, DOUBLE)
        } else {
            blk.sitofp(I32, &int, DOUBLE)
        };
        let lane = elem.lane.as_ref().map(|(ty, _)| {
            if kind == KIND_UINT8_CLAMPED {
                let wide = if unsigned {
                    blk.zext(I32, &int, I64)
                } else {
                    blk.sext(I32, &int, I64)
                };
                emit_clamp_i64(blk, &wide)
            } else if *ty == I32 {
                int.clone()
            } else {
                blk.trunc(I32, &int, *ty)
            }
        });
        return RmwNew { new, lane };
    }
    if let (Some((ty, lane)), RmwRhs::Int(v), BinaryOp::Add | BinaryOp::Sub) = (&elem.lane, rhs, op)
    {
        let blk = ctx.block();
        let wide = if is_signed_int_kind(kind) {
            blk.sext(*ty, lane, I64)
        } else {
            blk.zext(*ty, lane, I64)
        };
        let sum = if matches!(op, BinaryOp::Sub) {
            blk.sub(I64, &wide, &v.to_string())
        } else {
            blk.add(I64, &wide, &v.to_string())
        };
        let new = blk.sitofp(I64, &sum, DOUBLE);
        let stored = if kind == KIND_UINT8_CLAMPED {
            emit_clamp_i64(blk, &sum)
        } else {
            blk.trunc(I64, &sum, *ty)
        };
        return RmwNew {
            new,
            lane: Some(stored),
        };
    }
    let r = match rhs {
        RmwRhs::Int(v) => crate::nanbox::double_literal(*v as f64),
        RmwRhs::Number(v) => v.clone(),
    };
    let old = elem.old.clone();
    let new = match op {
        BinaryOp::Add => ctx.block().fadd(&old, &r),
        BinaryOp::Sub => ctx.block().fsub(&old, &r),
        BinaryOp::Mul => ctx.block().fmul(&old, &r),
        BinaryOp::Div => ctx.block().fdiv(&old, &r),
        BinaryOp::Mod => ctx.block().call_gc_leaf(
            DOUBLE,
            crate::codegen::numeric_remainder::CHECKED_NUMBER_REMAINDER,
            &[(DOUBLE, &old), (DOUBLE, &r)],
        ),
        _ => unreachable!("rmw_op_admitted"),
    };
    RmwNew { new, lane: None }
}

/// An integer clamped to [0, 255], as the Uint8Clamped lane.
fn emit_clamp_i64(blk: &mut crate::block::LlBlock, wide: &str) -> String {
    let neg = blk.icmp_slt(I64, wide, "0");
    let low = blk.select(I1, &neg, I64, "0", wide);
    let high = blk.icmp_sgt(I64, &low, "255");
    let clamped = blk.select(I1, &high, I64, "255", &low);
    blk.trunc(I64, &clamped, I8)
}

/// R-TA-KIND-RMW, step 3: ONE store of the new element at `ptr`. A lane the
/// integer lane computed is stored as is; a Number is converted by the kind
/// (`emit_number_lane`), and a Number outside the inline conversion's range
/// (|v| >= 2^63, NaN or an infinity for the truncating kinds) branches to
/// `set_miss`, which completes the `[[Set]]` with `new`. Elements are raw
/// bytes: no barrier.
pub(crate) fn emit_rmw_store(
    ctx: &mut FnCtx<'_>,
    ptr: &str,
    kind: u8,
    value: &RmwNew,
    set_miss: &str,
) {
    if let Some(lane) = &value.lane {
        // GC_STORE_AUDIT(POINTER_FREE): typed-array element bytes.
        ctx.block().store(lane_ty(kind), lane, ptr);
        return;
    }
    let (ok, clamped) = emit_number_lane_admit(ctx.block(), &value.new, kind, false);
    if ok == "true" {
        emit_number_lane_store(ctx.block(), ptr, &value.new, kind, clamped);
        return;
    }
    let store = ctx.new_block("tael.rmw.store");
    let store_l = ctx.block_label(store);
    ctx.block().cond_br(&ok, &store_l, set_miss);
    ctx.current_block = store;
    emit_number_lane_store(ctx.block(), ptr, &value.new, kind, clamped);
}

/// Whether the Number `value` converts inline to `kind`'s element, and the
/// Uint8Clamped lane (ToUint8Clamp, 7.1.12) when that is the kind. `boxed`:
/// `value` may be a NaN-boxed non-Number, which must fail (a float kind then
/// tests for a plain double too).
fn emit_number_lane_admit(
    blk: &mut crate::block::LlBlock,
    value: &str,
    kind: u8,
    boxed: bool,
) -> (String, Option<String>) {
    let integer_lane = !matches!(kind, 6 | 7 | KIND_UINT8_CLAMPED);
    let ok = if integer_lane {
        // |v| < 2^63: a finite Number whose ToInt32 is the low half of
        // `fptosi i64`. The compare is ordered, so NaN, and with it every
        // NaN-boxed value, fails; so do the infinities and huge values. A
        // float compare, not a test of the exponent bits: it needs no
        // 64-bit immediate in a general register (a hot copy loop that had
        // none free paid a 22-move register rotation per element for one),
        // and LLVM folds it per incoming value of a phi, so the in-range arm
        // of a typed read (`uitofp`) skips it.
        let magnitude = blk.call(DOUBLE, "llvm.fabs.f64", &[(DOUBLE, value)]);
        blk.fcmp("olt", &magnitude, "0x43E0000000000000")
    } else if boxed {
        let bits = blk.bitcast_double_to_i64(value);
        crate::codegen::emit_plain_number_bits_test(blk, &bits)
    } else {
        "true".to_string()
    };
    let mut clamped = None;
    if kind == KIND_UINT8_CLAMPED {
        // ToUint8Clamp of a Number: NaN, -0 and anything not above +0 give
        // 0, anything at or above 255 gives 255, the rest rounds half to
        // even.
        let above = blk.fcmp("ogt", value, "0.0");
        let low = blk.select(I1, &above, DOUBLE, value, "0.0");
        let below = blk.fcmp("olt", &low, "255.0");
        let clamp = blk.select(I1, &below, DOUBLE, &low, "255.0");
        let even = blk.call(DOUBLE, "llvm.roundeven.f64", &[(DOUBLE, &clamp)]);
        clamped = Some(blk.fptosi(DOUBLE, &even, I32));
    }
    (ok, clamped)
}

/// R-TA-STORE-NUMBER: the integer kinds whose element conversion is modular
/// (ToIntN / ToUintN, N <= 32: ECMA-262 7.1.6-7.1.11), so it is the same
/// conversion of ToInt32 of the value. A store of a proven Number (a plain
/// double: `math_operand_is_proven_number`) to such a kind takes the exact
/// inline ToInt32 (`FnCtx::toint32_wrap`: `fptosi` below 2^63, the
/// branchless tower for NaN, the infinities and larger magnitudes) instead
/// of sending what `fptosi` cannot take to the runtime exit. Uint8Clamped
/// (not modular) keeps its clamp.
fn is_modular_kind(kind: u8) -> bool {
    is_int_kind(kind) && kind != KIND_UINT8_CLAMPED
}

/// Store an i32 lane that is ToInt32 of the value (`store_lane_admitted`) as
/// integer `kind`'s element: its low bits, or for Uint8Clamped (a lane that
/// is the exact value) the value clamped to [0, 255]. Elements are raw
/// bytes: no barrier.
fn emit_int_lane_store(blk: &mut crate::block::LlBlock, ptr: &str, int: &str, kind: u8) {
    let ty = lane_ty(kind);
    let narrowed = if kind == KIND_UINT8_CLAMPED && store_lane_mode() != LaneMode::Sabotage {
        let wide = blk.sext(I32, int, I64);
        emit_clamp_i64(blk, &wide)
    } else if ty == I32 {
        int.to_string()
    } else {
        blk.trunc(I32, int, ty)
    };
    // GC_STORE_AUDIT(POINTER_FREE): typed-array element bytes.
    blk.store(ty, &narrowed, ptr);
}

/// Store an admitted Number (`emit_number_lane_admit`) as `kind`'s element.
fn emit_number_lane_store(
    blk: &mut crate::block::LlBlock,
    ptr: &str,
    value: &str,
    kind: u8,
    clamped: Option<String>,
) {
    match kind {
        6 => {
            let narrowed = blk.fptrunc(DOUBLE, value, F32);
            blk.store(F32, &narrowed, ptr);
        }
        7 => blk.store(DOUBLE, value, ptr),
        _ => {
            let int = match clamped {
                Some(int) => int,
                None => {
                    // In range (checked): truncation, then the low 32 bits,
                    // is ToInt32.
                    let wide = blk.fptosi(DOUBLE, value, I64);
                    blk.trunc(I64, &wide, I32)
                }
            };
            let ty = lane_ty(kind);
            let narrowed = if ty == I32 {
                int
            } else {
                blk.trunc(I32, &int, ty)
            };
            blk.store(ty, &narrowed, ptr);
        }
    }
}

/// The admitted arm of R-TA-KIND-UPDATE (`x[k]++` / `x[k]--`): the
/// read-modify-write arm with `+ 1` / `- 1` (`emit_rmw_load`, `rmw_compute`,
/// `emit_rmw_store`). The step needs no right operand to run, so nothing can
/// intervene between the load and the store, and an integer kind's store is
/// always the exact lane (no miss after the load). Returns `(old, new)` as
/// Numbers; the element stored is the kind's conversion of `new`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_update_arm(
    ctx: &mut FnCtx<'_>,
    boxed: &str,
    key: &Lane,
    kind: u8,
    integer_index: bool,
    proven: Proof,
    held: Option<&(String, String)>,
    decrement: bool,
    miss: &str,
) -> (String, String) {
    let elem = emit_rmw_load(
        ctx,
        boxed,
        key,
        kind,
        integer_index,
        proven,
        held,
        miss,
        "tael.upd.store",
    );
    let op = if decrement {
        BinaryOp::Sub
    } else {
        BinaryOp::Add
    };
    let new = rmw_compute(ctx, &elem, kind, op, &RmwRhs::Int(1));
    // Float kinds: fptrunc / the double itself, never a miss.
    emit_rmw_store(ctx, &elem.ptr, kind, &new, miss);
    (elem.old, new.new)
}
/// R-TA-I32-LEAF: an element read that is an operand of a bitwise operator
/// (`| & ^ << >> >>>`, `~`), at a site whose receiver kind this lowering
/// selects (`selected_kind`: a facts-proven or binding kind) and is an integer
/// kind. The admitted read yields the element as int32 directly (Int8/Int16
/// sign-extended, Uint8/Uint16 zero-extended, Int32 and Uint32 as their
/// bits: ToInt32 of a Uint32 element is its bits). Every other case leaves
/// through the shared `[[Get]]` exit and the operator's own ToInt32
/// (`js_number_coerce`, then the wrap), exact for every value.
/// R-TA-I32-LEAF: `try_lower_read_i32` lowers this read (its own gate), so
/// the i32 chain may take the read as a 32-bit leaf. A non-index key (`1.5`,
/// `-1`, `NaN`) is admitted too: the lane's address test checks that the key
/// is an integer in range, and every other key takes the `[[Get]]` exit.
pub(crate) fn read_i32_is_lowerable(
    ctx: &FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
) -> bool {
    selected_kind(ctx, object, element_offset)
        .is_some_and(|(kind, _)| is_int_kind(kind) && key_is_element_candidate(ctx, index))
}

pub(crate) fn try_lower_read_i32(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
) -> Result<Option<String>> {
    let Some((kind, proven)) = selected_kind(ctx, object, element_offset) else {
        return Ok(None);
    };
    if !is_int_kind(kind) || !key_is_element_candidate(ctx, index) {
        return Ok(None);
    }
    let integer_index = super::index_get::numeric_index_has_integer_array_index_proof(ctx, index);
    let (hoisted, in_range) = hoisted_for(ctx, object, index, kind);
    let held = held_for(ctx, object, kind, proven);
    let in_bounds = fixed_in_bounds(ctx, object, element_offset, proven);
    let fixed = fixed_for(ctx, object, kind, proven);
    with_receiver_and_key(ctx, object, index, |ctx, boxed, key| {
        let slow = ctx.new_cold_block("tael.i32.slow");
        let done = ctx.new_block("tael.i32.done");
        let slow_l = ctx.block_label(slow);
        let done_l = ctx.block_label(done);
        let admit = Admit {
            kind,
            integer_index,
            proven,
            hoisted: hoisted.as_ref(),
            in_range,
            drop_bounds: sabotaged("r1"),
            in_bounds,
            held: held.clone(),
            fixed,
        };
        let ptr = emit_admitted_address(ctx, boxed, key, &admit, &slow_l);
        let lane = emit_int_lane(ctx.block(), &ptr, kind, I32, LaneMem::Plain);
        let fast_end = ctx.block().label.clone();
        ctx.block().br(&done_l);
        ctx.current_block = slow;
        let wrapped = if quiet_miss(kind, proven, key, integer_index) {
            // R-TA-OOB-QUIET: ToInt32(ToNumber(undefined)) = 0.
            "0".to_string()
        } else {
            let _fallback_decision = crate::fallback_diag::decision(
                "typed element guard declined; complete dynamic indexed semantics required",
                "receiver brand/index/value admissibility",
            );
            let key = key.number(ctx);
            let fallback = ctx.block().call(
                DOUBLE,
                "js_dyn_index_get",
                &[(DOUBLE, boxed), (DOUBLE, &key)],
            );
            // Check mode: a read the facts prove a Number (never `undefined`)
            // may be an i32 chain leaf under `+ - *` (R-TA-KIND-READ); the
            // complete read must then give a plain Number.
            if let Some(fact) = super::facts_canonical::element(ctx, element_offset) {
                super::facts_canonical::witness(ctx, &fallback, fact, "typed i32 read")?;
            }
            let number = ctx
                .block()
                .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &fallback)]);
            ctx.block().toint32(&number)
        };
        let slow_end = ctx.block().label.clone();
        ctx.block().br(&done_l);
        ctx.current_block = done;
        let value = ctx
            .block()
            .phi(I32, &[(&lane, &fast_end), (&wrapped, &slow_end)]);
        ctx.record_lowered_value(
            "TypedArrayGet",
            None,
            "TypedArrayGet.int_kind_i32",
            &crate::native_value::LoweredValue::i32(value.clone()),
            None,
            None,
            None,
            false,
            false,
            vec![format!("kind={kind}"), proof_note(proven).to_string()],
        );
        Ok(Some(value))
    })
}

/// One side of an R-TA-INT-CMP compare.
enum IntOperand<'e> {
    /// `object[index]` of an integer kind; `object` and `index` are each a
    /// binding read or a numeric literal.
    Element {
        object: &'e Expr,
        index: &'e Expr,
        kind: u8,
        proven: Proof,
    },
    /// An integer Number: a literal, or a module `const` the facts prove one
    /// integer (`facts_const_number`), whose read is still lowered in order
    /// (its dead-zone check).
    Constant(i64, Option<&'e Expr>),
    /// R-INT-CMP-U8: `object[index]` of an integer kind where `object` is a
    /// binding the declaration-selected tier reads (`ta_element_read`: a
    /// declared `Uint8Array`, `Buffer`, `Int8Array`, ... local, parameter or
    /// module binding). The read keeps that tier's admission.
    Declared {
        object: &'e Expr,
        index: &'e Expr,
        kind: u8,
    },
    /// A binding read whose every value is an integer of a proven range
    /// (`range_facts::int_range_expr`), such as `const k = x & 4095`. Its
    /// Number is that integer, so its i64 is exact.
    Ranged(&'e Expr),
}

/// Re-evaluating it is unobservable and yields the same value: a binding
/// read (no user code, no write) or a literal.
fn reevaluable(e: &Expr) -> bool {
    matches!(e, Expr::LocalGet(_) | Expr::Integer(_) | Expr::Number(_))
}

/// A sum or difference of binding reads and literals, nested to any depth.
fn sum_of_reevaluable(e: &Expr) -> bool {
    match e {
        Expr::Binary {
            op: BinaryOp::Add | BinaryOp::Sub,
            left,
            right,
            ..
        } => {
            (reevaluable(left) || sum_of_reevaluable(left))
                && (reevaluable(right) || sum_of_reevaluable(right))
        }
        _ => false,
    }
}

/// A key whose second evaluation is unobservable: [`reevaluable`], or a sum
/// or difference of such parts that is Number arithmetic on every evaluation
/// (`key_is_number`: no operand can be a string or an object, so neither
/// evaluation runs user code or allocates).
fn reevaluable_key(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    reevaluable(index)
        || (sum_of_reevaluable(index) && super::ta_element_read::key_is_number(ctx, index))
}

/// Negative control for the R-INT-CMP-U8 fixtures
/// (`tests/parity/language/typed-array/int-cmp-*.ts`):
/// `PERRY_INT_CMP_SABOTAGE=unsigned` compares every kind unsigned (the
/// Int8Array case must differ from node), `=bounds` drops the declared
/// read's bounds test (the out-of-bounds case must differ).
fn int_cmp_sabotage(rule: &str) -> bool {
    std::env::var("PERRY_INT_CMP_SABOTAGE").as_deref() == Ok(rule)
}

const SAFE_INTEGER: f64 = 9_007_199_254_740_992.0;

fn int_operand<'e>(ctx: &FnCtx<'_>, e: &'e Expr) -> Option<IntOperand<'e>> {
    let read = match e {
        Expr::IndexGet {
            object,
            index,
            element_offset,
            ..
        }
        | Expr::Uint8ArrayGet {
            array: object,
            index,
            element_offset,
        }
        | Expr::BufferIndexGet {
            buffer: object,
            index,
            element_offset,
        } => Some((object.as_ref(), index.as_ref(), *element_offset)),
        _ => None,
    };
    if let Some((object, index, element_offset)) = read {
        if !reevaluable(object) || !reevaluable_key(ctx, index) {
            return None;
        }
        if let Some((kind, proven)) = selected_kind(ctx, object, element_offset) {
            if !is_int_kind(kind) || !key_is_element_candidate(ctx, index) {
                return None;
            }
            return Some(IntOperand::Element {
                object,
                index,
                kind,
                proven,
            });
        }
        // The declaration-selected tier (`ta_element_read::applies`).
        let kind = super::ta_element_read::receiver_kind(ctx, object)?;
        if !is_int_kind(kind) || super::compare::is_proven_symbol_expr(ctx, index) {
            return None;
        }
        return Some(IntOperand::Declared {
            object,
            index,
            kind,
        });
    }
    match e {
        Expr::Integer(n) if (*n as f64).abs() <= SAFE_INTEGER => {
            Some(IntOperand::Constant(*n, None))
        }
        Expr::Number(n) if n.is_finite() && n.fract() == 0.0 && n.abs() <= SAFE_INTEGER => {
            Some(IntOperand::Constant(*n as i64, None))
        }
        Expr::LocalGet(id) => super::literals_vars::facts_const_number::value(ctx, *id)
            .filter(|n| (*n as f64).abs() <= SAFE_INTEGER)
            .map(|n| IntOperand::Constant(n, Some(e)))
            .or_else(|| {
                super::range_facts::int_range_expr(ctx, e)
                    .filter(|r| {
                        int_cmp_ranged()
                            && (r.min as f64).abs() <= SAFE_INTEGER
                            && (r.max as f64).abs() <= SAFE_INTEGER
                    })
                    .map(|_| IntOperand::Ranged(e))
            }),
        _ => None,
    }
}

/// `PERRY_INT_CMP_RANGED=0` keeps a ranged binding read off the integer
/// compare (the element is then compared as a double).
fn int_cmp_ranged() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_INT_CMP_RANGED").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// R-TA-INT-CMP: a compare whose operands are integer-kind element reads, or
/// one such read and an integer constant. Both operands are Numbers whenever
/// every read is admitted inline, and integers, so every operator (`===`,
/// `==`, `!==`, `!=`, `<`, `<=`, `>`, `>=`) is one signed `icmp` of the
/// elements widened to i64 (no NaN, no -0 can occur). The operands' parts
/// are evaluated in order, each read admitted (owner, integral key, bounds)
/// and loaded before the next operand is evaluated. Any guard failing sends
/// the whole compare to its existing lowering (`slow_boxed`, the boxed
/// compare without this rule), which evaluates the
/// operands again in order: every part is a binding read or a literal, and
/// what ran before the failing guard (reads, pure tests, loads) has no
/// effect, so the second evaluation is the only observable one. Returns the
/// result as `i1`.
pub(crate) fn try_lower_int_compare<'f>(
    ctx: &mut FnCtx<'f>,
    op: CompareOp,
    left: &Expr,
    right: &Expr,
    slow_boxed: impl FnOnce(&mut FnCtx<'f>) -> Result<String>,
) -> Result<Option<String>> {
    let Some(arms) = int_compare_arms(ctx, op, left, right, slow_boxed)? else {
        return Ok(None);
    };
    let done = ctx.new_block("tael.icmp.done");
    let done_l = ctx.block_label(done);
    ctx.func.blocks_mut()[arms.fast_block].br(&done_l);
    ctx.block().br(&done_l);
    ctx.current_block = done;
    let result = ctx.block().phi(
        I1,
        &[
            (&arms.fast_bit, &arms.fast_end),
            (&arms.slow_bit, &arms.slow_end),
        ],
    );
    let mut notes = arms.notes;
    notes.push(format!("op={op:?}"));
    ctx.record_lowered_value(
        "Compare",
        None,
        "ordinary_expr_value.typed_element_int_compare_i1",
        &crate::native_value::LoweredValue::i1(result.clone()),
        None,
        None,
        None,
        false,
        false,
        notes,
    );
    Ok(Some(result))
}

/// R-TA-INT-CMP-BRANCH: [`try_lower_int_compare`] as the test of a branch.
/// Each arm branches on its own bit to `then_l` / `else_l`, so the inline
/// arm's `icmp` is the branch condition itself: no `i1` join for the slow
/// arm (out-of-bounds, a miss of the receiver test) to materialize on the
/// inline path. The same operands are evaluated in the same order with the
/// same results; only where the two bits meet changes. False (nothing
/// emitted) when the rule does not apply. `PERRY_INT_CMP_BRANCH=0` keeps the
/// joined bit.
pub(crate) fn try_branch_int_compare<'f>(
    ctx: &mut FnCtx<'f>,
    op: CompareOp,
    left: &Expr,
    right: &Expr,
    slow_boxed: impl FnOnce(&mut FnCtx<'f>) -> Result<String>,
    then_l: &str,
    else_l: &str,
) -> Result<bool> {
    if !int_cmp_branch() {
        return Ok(false);
    }
    let Some(arms) = int_compare_arms(ctx, op, left, right, slow_boxed)? else {
        return Ok(false);
    };
    ctx.func.blocks_mut()[arms.fast_block].cond_br(&arms.fast_bit, then_l, else_l);
    ctx.block().cond_br(&arms.slow_bit, then_l, else_l);
    Ok(true)
}

/// `PERRY_NOPOLL_DECLARED=0`: a declared receiver's element compare inside a
/// call-free loop copy keeps its per-access admission instead of the
/// receiver the copy admitted at its entry.
fn hoisted_declared() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_NOPOLL_DECLARED").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// `PERRY_INT_CMP_BRANCH=0`: an `if` over an integer element compare tests
/// the joined bit (the lowering before R-TA-INT-CMP-BRANCH).
fn int_cmp_branch() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_INT_CMP_BRANCH").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// The two arms of an integer element compare, both left open: the inline
/// arm ends in `fast_block` (its label `fast_end`) with `fast_bit`; the slow
/// arm is the current block (label `slow_end`) with `slow_bit`.
struct IntCompareArms {
    fast_block: usize,
    fast_bit: String,
    fast_end: String,
    slow_bit: String,
    slow_end: String,
    notes: Vec<String>,
}

/// R-TA-OOB-QUIET of a compare: every operand's guard fails only for
/// `undefined` (the caller tests each read), and one `undefined` decides the
/// result. A relational operator is false (NaN). Equality is decided when
/// the other operand is an integer; two reads may both miss, and
/// `undefined === undefined`. The operands behind the failing guard are not
/// evaluated, so none may throw (a binding in its dead zone).
fn quiet_compare(ctx: &FnCtx<'_>, op: CompareOp, l: &IntOperand<'_>, r: &IntOperand<'_>) -> bool {
    let settled = |e: &Expr| {
        matches!(e, Expr::LocalGet(id)
        if !ctx.strings.tdz_seeded.contains(id) && !ctx.module_globals.contains_key(id))
    };
    let constant = match (l, r) {
        (IntOperand::Element { .. }, IntOperand::Element { object, index, .. }) => {
            return matches!(
                op,
                CompareOp::Lt | CompareOp::Le | CompareOp::Gt | CompareOp::Ge
            ) && settled(object)
                && local_reads_settled(index, &settled);
        }
        (IntOperand::Element { .. }, other) => other,
        // The constant is evaluated ahead of the read.
        (IntOperand::Constant(..) | IntOperand::Ranged(_), IntOperand::Element { .. }) => {
            return true;
        }
        _ => return false,
    };
    match constant {
        IntOperand::Constant(_, read) => read.is_none_or(settled),
        IntOperand::Ranged(read) => settled(read),
        IntOperand::Element { .. } | IntOperand::Declared { .. } => false,
    }
}

/// Every binding a [`reevaluable_key`] reads passes `settled`.
fn local_reads_settled(e: &Expr, settled: &dyn Fn(&Expr) -> bool) -> bool {
    match e {
        Expr::Binary { left, right, .. } => {
            local_reads_settled(left, settled) && local_reads_settled(right, settled)
        }
        Expr::Integer(_) | Expr::Number(_) => true,
        _ => settled(e),
    }
}

fn int_compare_arms<'f>(
    ctx: &mut FnCtx<'f>,
    op: CompareOp,
    left: &Expr,
    right: &Expr,
    slow_boxed: impl FnOnce(&mut FnCtx<'f>) -> Result<String>,
) -> Result<Option<IntCompareArms>> {
    if ctx.disable_buffer_fast_path || ctx.ta_int_cmp_off {
        return Ok(None);
    }
    let Some(l) = int_operand(ctx, left) else {
        return Ok(None);
    };
    let Some(r) = int_operand(ctx, right) else {
        return Ok(None);
    };
    if matches!(
        (&l, &r),
        (
            IntOperand::Constant(..) | IntOperand::Ranged(_),
            IntOperand::Constant(..) | IntOperand::Ranged(_)
        )
    ) {
        return Ok(None);
    }
    let pred = match op {
        CompareOp::Eq | CompareOp::LooseEq => "eq",
        CompareOp::Ne | CompareOp::LooseNe => "ne",
        CompareOp::Lt => "slt",
        CompareOp::Le => "sle",
        CompareOp::Gt => "sgt",
        CompareOp::Ge => "sge",
    };
    let slow = ctx.new_cold_block("tael.icmp.slow");
    let slow_l = ctx.block_label(slow);
    let mut lanes = Vec::with_capacity(2);
    let mut notes = Vec::new();
    let mut quiet = quiet_compare(ctx, op, &l, &r);
    for operand in [&l, &r] {
        match operand {
            IntOperand::Element {
                object,
                index,
                kind,
                proven,
            } => {
                let integer_index =
                    super::index_get::numeric_index_has_integer_array_index_proof(ctx, index);
                let (hoisted, in_range) = hoisted_for(ctx, object, index, *kind);
                let held = held_for(ctx, object, *kind, *proven);
                let boxed = super::lower_expr(ctx, object)?;
                let key = lower_key(ctx, index, integer_key(ctx, index))?;
                let admit = Admit {
                    kind: *kind,
                    integer_index,
                    proven: *proven,
                    hoisted: hoisted.as_ref(),
                    in_range,
                    drop_bounds: sabotaged("r2"),
                    in_bounds: false,
                    held,
                    fixed: fixed_for(ctx, object, *kind, *proven),
                };
                quiet &= quiet_miss(*kind, *proven, &key, integer_index);
                let ptr = emit_admitted_address(ctx, &boxed, &key, &admit, &slow_l);
                lanes.push(emit_int_lane(ctx.block(), &ptr, *kind, I64, LaneMem::Plain));
                notes.push(format!("kind={kind}"));
                notes.push(proof_note(*proven).to_string());
            }
            IntOperand::Declared {
                object,
                index,
                kind,
            } if hoisted_declared() && hoisted_for(ctx, object, index, *kind).0.is_some() => {
                // R-NOPOLL-DECLARED: the enclosing call-free copy admitted
                // the receiver once at its entry (owner or plain view of the
                // kind, else the whole loop runs generic) and holds its length
                // and element base: the read is the bounds test and the load,
                // with no per-access receiver test or proof state.
                let integer_index =
                    super::index_get::numeric_index_has_integer_array_index_proof(ctx, index);
                let (hoisted, in_range) = hoisted_for(ctx, object, index, *kind);
                let boxed = super::lower_expr(ctx, object)?;
                let key = lower_key(ctx, index, integer_key(ctx, index))?;
                let admit = Admit {
                    kind: *kind,
                    integer_index,
                    proven: Proof::Brand,
                    hoisted: hoisted.as_ref(),
                    in_range,
                    drop_bounds: sabotaged("r2"),
                    in_bounds: false,
                    held: None,
                    fixed: None,
                };
                let ptr = emit_admitted_address(ctx, &boxed, &key, &admit, &slow_l);
                lanes.push(emit_int_lane(ctx.block(), &ptr, *kind, I64, LaneMem::Plain));
                notes.push(format!("kind={kind}"));
                notes.push("declared;hoisted".to_string());
            }
            IntOperand::Declared {
                object,
                index,
                kind,
            } => {
                let integer_index =
                    super::index_get::numeric_index_has_integer_array_index_proof(ctx, index);
                let boxed = super::lower_expr(ctx, object)?;
                let key = super::lower_expr(ctx, index)?;
                let ptr = super::ta_element_read::emit_address_or_miss(
                    ctx,
                    object,
                    &boxed,
                    &key,
                    *kind,
                    integer_index,
                    &slow_l,
                    sabotaged("r2") || int_cmp_sabotage("bounds"),
                );
                lanes.push(emit_int_lane(
                    ctx.block(),
                    &ptr,
                    *kind,
                    I64,
                    LaneMem::shared(),
                ));
                notes.push(format!("kind={kind}"));
                notes.push("declared".to_string());
            }
            IntOperand::Constant(value, read) => {
                if let Some(read) = read {
                    super::lower_expr(ctx, read)?;
                }
                lanes.push(value.to_string());
            }
            IntOperand::Ranged(read) => {
                let d = super::lower_expr(ctx, read)?;
                let blk = ctx.block();
                let k = match blk.exact_double_source(&d) {
                    Some(k) => k,
                    None => blk.fptosi(DOUBLE, &d, I64),
                };
                lanes.push(k);
                notes.push("ranged".to_string());
            }
        }
    }
    let pred = if int_cmp_sabotage("unsigned") {
        pred.replace('s', "u")
    } else {
        pred.to_string()
    };
    let blk = ctx.block();
    let bit = blk.fresh_reg();
    blk.emit_raw(format!(
        "{bit} = icmp {pred} i64 {}, {}",
        lanes[0], lanes[1]
    ));
    let fast_end = blk.label.clone();
    let fast_block = ctx.current_block;
    ctx.current_block = slow;
    if quiet {
        let missed = matches!(op, CompareOp::Ne | CompareOp::LooseNe);
        return Ok(Some(IntCompareArms {
            fast_block,
            fast_bit: bit,
            fast_end,
            slow_bit: missed.to_string(),
            slow_end: slow_l,
            notes,
        }));
    }
    // The slow path is the compare's lowering without this rule: it must not
    // take the rule again (it would re-enter here for the same compare and never end).
    let was_off = std::mem::replace(&mut ctx.ta_int_cmp_off, true);
    let boxed = slow_boxed(ctx);
    ctx.ta_int_cmp_off = was_off;
    let boxed = boxed?;
    let bits = ctx.block().bitcast_double_to_i64(&boxed);
    let slow_bit = ctx.block().icmp_eq(I64, &bits, crate::nanbox::TAG_TRUE_I64);
    let slow_end = ctx.block().label.clone();
    Ok(Some(IntCompareArms {
        fast_block,
        fast_bit: bit,
        fast_end,
        slow_bit,
        slow_end,
        notes,
    }))
}

/// An element read of a declared typed array, or an immutable binding of one.
/// A selection hint only: the relational lowering below is exact for every
/// value, so a wrong hint costs speed, never an answer.
pub(crate) fn yields_element(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    match expr {
        Expr::IndexGet { object, .. } | Expr::RegionOut { object, .. } => {
            declared_kind(ctx, object).is_some_and(|kind| !is_bigint(kind))
        }
        Expr::LocalGet(id) => ctx.typed_element_locals.contains(id),
        _ => false,
    }
}

/// `x < n` (and `<=`, `>`, `>=`) where `x` is an element read and `n` a raw
/// double: the ordered case is one `fcmp`; the unordered case (NaN, undefined
/// or any NaN-boxed value) takes the runtime relational helper.
pub(crate) fn try_lower_relational(
    ctx: &mut FnCtx<'_>,
    op: CompareOp,
    left: &Expr,
    right: &Expr,
) -> Result<Option<String>> {
    let (pred, helper) = match op {
        CompareOp::Lt => ("olt", "js_rel_lt"),
        CompareOp::Le => ("ole", "js_rel_le"),
        CompareOp::Gt => ("ogt", "js_rel_gt"),
        CompareOp::Ge => ("oge", "js_rel_ge"),
        _ => return Ok(None),
    };
    if let Some(bit) = super::int_or_miss::try_lower_relational(ctx, op, left, right)? {
        return Ok(Some(bit));
    }
    if let Some(bit) = super::oob_nan::try_lower_relational(ctx, pred, helper, left, right)? {
        return Ok(Some(bit));
    }
    let number = |ctx: &FnCtx<'_>, e: &Expr| {
        crate::type_analysis::is_numeric_expr(ctx, e)
            && !crate::type_analysis::expr_may_return_boxed_value_from_raw_f64_fallback(ctx, e)
            && crate::type_analysis::expr_produces_canonical_raw_f64(ctx, e)
    };
    let element_left = if yields_element(ctx, left) && number(ctx, right) {
        true
    } else if yields_element(ctx, right) && number(ctx, left) {
        false
    } else {
        return Ok(None);
    };
    crate::rooting::with_operands_rooted(ctx, &[left, right], |ctx, values| {
        let (l, r) = (values[0].clone(), values[1].clone());
        let element = if element_left { &l } else { &r };
        // Ordered and true decides at once; otherwise an unordered element
        // (NaN or any NaN-boxed value) takes the runtime helper.
        let unordered = ctx.new_block("tael.rel.unordered");
        let slow = ctx.new_cold_block("tael.rel.slow");
        let done = ctx.new_block("tael.rel.done");
        let unordered_l = ctx.block_label(unordered);
        let slow_l = ctx.block_label(slow);
        let done_l = ctx.block_label(done);
        let fast_bit = ctx.block().fcmp(pred, &l, &r);
        let entry_end = ctx.block().label.clone();
        ctx.block().cond_br(&fast_bit, &done_l, &unordered_l);
        ctx.current_block = unordered;
        let nan = ctx.block().fcmp("uno", element, element);
        ctx.block().cond_br(&nan, &slow_l, &done_l);
        ctx.current_block = slow;
        let result = ctx
            .block()
            .call(DOUBLE, helper, &[(DOUBLE, &l), (DOUBLE, &r)]);
        let bits = ctx.block().bitcast_double_to_i64(&result);
        let slow_bit = ctx.block().icmp_eq(I64, &bits, crate::nanbox::TAG_TRUE_I64);
        let slow_end = ctx.block().label.clone();
        ctx.block().br(&done_l);
        ctx.current_block = done;
        Ok(Some(ctx.block().phi(
            I1,
            &[
                ("true", &entry_end),
                ("false", &unordered_l),
                (&slow_bit, &slow_end),
            ],
        )))
    })
}

/// R-U8-ARITH (`u8_arith`): the integer kind of a read whose value is the
/// element or `undefined` and nothing else: a PROVEN owner site (R-TA-VIEW:
/// or owner-or-view site; a view's integer-index `[[Get]]` is the same
/// TypedArrayGetElement) of a kind whose elements fit int32 (Uint32 does
/// not), read with a Number key.
pub(crate) fn proven_int_read_kind(
    ctx: &FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
) -> Option<u8> {
    proven_int_read(ctx, object, index, element_offset).map(|(kind, _)| kind)
}

/// `proven_int_read_kind` with the site's proof (`Proof::Owner`,
/// `Proof::OwnerOrView` or `Proof::OwnerOrViewOrNullish`), which selects the
/// receiver test and the element base. A `null` / `undefined` receiver of
/// the last takes the lane's cold arm, the complete `[[Get]]`, which throws.
fn proven_int_read(
    ctx: &FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
) -> Option<(u8, Proof)> {
    let (kind, proven) = selected_kind(ctx, object, element_offset)?;
    (matches!(
        proven,
        Proof::Owner | Proof::OwnerOrView | Proof::OwnerOrViewOrNullish
    ) && matches!(kind, 0..=4 | KIND_UINT8_CLAMPED)
        && key_is_element_candidate(ctx, index)
        && super::ta_element_read::key_is_number(ctx, index))
    .then_some((kind, proven))
}

/// The value range of an element of integer kind `kind` (not Uint32).
pub(crate) fn int_kind_range(kind: u8) -> (i64, i64) {
    match kind {
        0 => (-128, 127),
        2 => (-32768, 32767),
        3 => (0, 65535),
        4 => (i32::MIN as i64, i32::MAX as i64),
        _ => (0, 255),
    }
}

/// The integer kinds whose store is ToIntN / ToUintN: the low bits of
/// ToInt32 (every integer kind but Uint8Clamped, which rounds and clamps).
pub(crate) fn wrapping_int_kind(kind: u8) -> bool {
    matches!(kind, 0..=5)
}

/// R-U8-ARITH: a [`proven_int_read_kind`] read as a lane pair `(v, nan)`:
/// the admitted arm is the element widened to `i32` (`nan` false); the cold
/// `[[Get]]` arm can only give `undefined` (`nan` true) or, for a key the
/// inline test did not admit that still names an element, the element.
pub(crate) fn try_lower_read_lane(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
) -> Result<Option<(String, String)>> {
    let Some((kind, proven)) = proven_int_read(ctx, object, index, element_offset) else {
        return Ok(None);
    };
    let integer_index = super::index_get::numeric_index_has_integer_array_index_proof(ctx, index);
    let (hoisted, in_range) = hoisted_for(ctx, object, index, kind);
    let held = held_for(ctx, object, kind, proven);
    let in_bounds = fixed_in_bounds(ctx, object, element_offset, proven);
    let fixed = fixed_for(ctx, object, kind, proven);
    with_receiver_and_key(ctx, object, index, |ctx, boxed, key| {
        let slow = ctx.new_cold_block("tael.lane.slow");
        let done = ctx.new_block("tael.lane.done");
        let slow_l = ctx.block_label(slow);
        let done_l = ctx.block_label(done);
        let admit = Admit {
            kind,
            integer_index,
            proven,
            hoisted: hoisted.as_ref(),
            in_range,
            drop_bounds: false,
            in_bounds,
            held: held.clone(),
            fixed,
        };
        let ptr = emit_admitted_address(ctx, boxed, key, &admit, &slow_l);
        let lane = emit_int_lane(ctx.block(), &ptr, kind, I32, LaneMem::Plain);
        let fast_end = ctx.block().label.clone();
        ctx.block().br(&done_l);
        ctx.current_block = slow;
        if ctx.u8_miss_arm.is_none() && quiet_miss(kind, proven, key, integer_index) {
            // R-TA-OOB-QUIET: the key names no element.
            ctx.block().br(&done_l);
            ctx.current_block = done;
            let blk = ctx.block();
            let value = blk.phi(I32, &[(&lane, &fast_end), ("0", &slow_l)]);
            let nan = blk.phi(I1, &[("false", &fast_end), ("true", &slow_l)]);
            return Ok(Some((value, nan)));
        }
        let _fallback_decision = crate::fallback_diag::decision(
            "typed element guard declined; complete dynamic indexed semantics required",
            "receiver brand/index/value admissibility",
        );
        let key = key.number(ctx);
        let fallback = ctx.block().call(
            DOUBLE,
            "js_dyn_index_get",
            &[(DOUBLE, boxed), (DOUBLE, &key)],
        );
        // The miss arm of a one-statement lane (`u8_arith::MissArm`): this
        // exit finishes the statement; the read's value is the hot one and
        // carries no flag.
        if ctx.u8_miss_arm.is_some() {
            super::u8_arith::miss_arm_finish(ctx, boxed, &fallback)?;
            ctx.current_block = done;
            super::u8_arith::miss_arm_hit(ctx, &lane);
            return Ok(Some((lane, "false".to_owned())));
        }
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(&fallback);
        let undef = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
        // Not `undefined`: an element of the kind, an exact int32.
        let number = blk.select(I1, &undef, DOUBLE, "0.0", &fallback);
        let wrapped = blk.toint32(&number);
        let slow_end = blk.label.clone();
        blk.br(&done_l);
        ctx.current_block = done;
        let blk = ctx.block();
        let value = blk.phi(I32, &[(&lane, &fast_end), (&wrapped, &slow_end)]);
        let nan = blk.phi(I1, &[("false", &fast_end), (&undef, &slow_end)]);
        ctx.record_lowered_value(
            "TypedArrayGet",
            None,
            "TypedArrayGet.int_kind_lane",
            &crate::native_value::LoweredValue::i32(value.clone()),
            None,
            None,
            None,
            false,
            false,
            vec![format!("kind={kind}"), proof_note(proven).to_string()],
        );
        Ok(Some((value, nan)))
    })
}

/// R-INT-OR-MISS: the integer kind the facts prove for every receiver value
/// of site `element_offset` (an owner or a view; `null` / `undefined`
/// throw). Never a BigInt kind. Facts only: the answer is the same at every
/// program point.
pub(crate) fn iom_site_kind(ctx: &FnCtx<'_>, element_offset: u32) -> Option<u8> {
    let (kind, proven) = site_proof(ctx, element_offset)?;
    (matches!(
        proven,
        Proof::Owner | Proof::OwnerOrView | Proof::OwnerOrViewOrNullish
    ) && is_int_kind(kind))
    .then_some(kind)
}

/// R-TA-KEY-MISS (wpfacts `ta_key_miss`): the key of the read at
/// `element_offset` is a Number, a BigInt or `undefined`, and under
/// `undefined` the read finds no property on any receiver or its chain. The
/// fact says nothing of a BigInt: the caller's key is an integer element or
/// a miss by its own site's kind, which is never a BigInt kind. Facts only,
/// under the gates of [`site_proof`].
pub(crate) fn iom_key_miss(ctx: &FnCtx<'_>, element_offset: u32) -> bool {
    element_offset != 0
        && !ctx.disable_buffer_fast_path
        && !ctx.wpfacts_off
        && !super::typed_feedback_emission_enabled()
        && ctx.wpfacts.ta_key_miss.contains(&element_offset)
}

/// Verify build: a missed pair key is the key `undefined`; the generic
/// `[[Get]]` under it must give `undefined` (R-TA-KEY-MISS), else exit 86.
fn verify_key_miss(ctx: &mut FnCtx<'_>, boxed: &str, miss: &str, element_offset: u32) {
    if !crate::verify_facts::enabled() {
        return;
    }
    crate::verify_facts::covered(
        crate::verify_facts::Fact::QuietSites,
        || serde_json::json!({ "ta_key_miss": element_offset }),
    );
    crate::verify_facts::tick(ctx);
    let ask = ctx.new_cold_block("tael.keymiss.ask");
    let bad = ctx.new_cold_block("tael.keymiss.bad");
    let next = ctx.new_block("tael.keymiss.ok");
    let (ask_l, bad_l, next_l) = (
        ctx.block_label(ask),
        ctx.block_label(bad),
        ctx.block_label(next),
    );
    ctx.block().cond_br(miss, &ask_l, &next_l);
    ctx.current_block = ask;
    let blk = ctx.block();
    let key = blk.bitcast_i64_to_double(crate::nanbox::TAG_UNDEFINED_I64);
    let got = blk.call(
        DOUBLE,
        "js_dyn_index_get",
        &[(DOUBLE, boxed), (DOUBLE, &key)],
    );
    let bits = blk.bitcast_double_to_i64(&got);
    let undef = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
    blk.cond_br(&undef, &next_l, &bad_l);
    ctx.current_block = bad;
    let site = crate::verify_facts::site_arg(
        ctx,
        "typed-array read under the key undefined finds a property",
        crate::verify_facts::Fact::QuietSites,
        &[],
    );
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, boxed)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}

/// R-INT-OR-MISS: `index` may name an element (no string, no symbol).
pub(crate) fn iom_key_candidate(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    key_is_element_candidate(ctx, index)
}

/// R-INT-OR-MISS: an [`iom_site_kind`] read with a Number key as a pair
/// `(v: i64, miss: i1)`. The admitted arm is the element, sign-extended for
/// Int8 / Int16 / Int32 and zero-extended for Uint8 / Uint8Clamped / Uint16
/// / Uint32 (`miss` false). The cold `[[Get]]` arm can only give
/// `undefined` (`miss` true) or, for a key the inline test did not admit
/// that still names an element, the element. `zero_extend` is a negative
/// control only.
///
/// `pair_key` (R-TA-KEY-MISS, `int_or_miss::pair_key`): the key is a pair
/// of that module, lowered after the object (13.3.3) as one `i64`, -1 where
/// it missed. The bounds test compares that full-width value unsigned, so
/// -1 takes the cold arm, whose `[[Get]]` under the Number -1 is
/// `undefined`. Every proof about the key's Numbers is off: none of them
/// covers the missed key, and with the test gone -1 would load ahead of the
/// elements.
pub(crate) fn try_lower_read_iom(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    element_offset: u32,
    zero_extend: bool,
    pair_key: bool,
) -> Result<Option<(String, String)>> {
    let Some((kind, proven)) = site_proof(ctx, element_offset) else {
        return Ok(None);
    };
    if iom_site_kind(ctx, element_offset).is_none() {
        return Ok(None);
    }
    let integer_index =
        !pair_key && super::index_get::numeric_index_has_integer_array_index_proof(ctx, index);
    let (hoisted, in_range) = if pair_key {
        (None, false)
    } else {
        hoisted_for(ctx, object, index, kind)
    };
    let held = held_for(ctx, object, kind, proven);
    let in_bounds = if pair_key {
        super::int_or_miss::pair_key_bounds_sabotaged()
    } else {
        fixed_in_bounds(ctx, object, element_offset, proven)
    };
    let fixed = fixed_for(ctx, object, kind, proven);
    let body = |ctx: &mut FnCtx<'_>, boxed: &str, key: &Lane, key_miss: Option<&str>| {
        if let Some(miss) = key_miss {
            verify_key_miss(ctx, boxed, miss, element_offset);
        }
        let slow = ctx.new_cold_block("tael.iom.slow");
        let done = ctx.new_block("tael.iom.done");
        let slow_l = ctx.block_label(slow);
        let done_l = ctx.block_label(done);
        let admit = Admit {
            kind,
            integer_index,
            proven,
            hoisted: hoisted.as_ref(),
            in_range,
            drop_bounds: false,
            in_bounds,
            held: held.clone(),
            fixed,
        };
        let ptr = emit_admitted_address(ctx, boxed, key, &admit, &slow_l);
        let lane_kind = if zero_extend && matches!(kind, 0 | 2 | 4) {
            kind + 1
        } else {
            kind
        };
        let lane = emit_int_lane(ctx.block(), &ptr, lane_kind, I64, LaneMem::Plain);
        let fast_end = ctx.block().label.clone();
        ctx.block().br(&done_l);
        ctx.current_block = slow;
        if quiet_miss(kind, proven, key, integer_index) {
            // R-TA-OOB-QUIET: the key names no element.
            ctx.block().br(&done_l);
            ctx.current_block = done;
            let blk = ctx.block();
            let value = blk.phi(I64, &[(&lane, &fast_end), ("0", &slow_l)]);
            let miss = blk.phi(I1, &[("false", &fast_end), ("true", &slow_l)]);
            return Ok(Some((value, miss)));
        }
        let _fallback_decision = crate::fallback_diag::decision(
            "typed element guard declined; complete dynamic indexed semantics required",
            "receiver brand/index/value admissibility",
        );
        let key = key.number(ctx);
        let fallback = ctx.block().call(
            DOUBLE,
            "js_dyn_index_get",
            &[(DOUBLE, boxed), (DOUBLE, &key)],
        );
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(&fallback);
        let undef = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
        // Not `undefined`: an element of the kind, an exact integer.
        let number = blk.select(I1, &undef, DOUBLE, "0.0", &fallback);
        let wide = blk.fptosi(DOUBLE, &number, I64);
        let slow_end = blk.label.clone();
        blk.br(&done_l);
        ctx.current_block = done;
        let blk = ctx.block();
        let value = blk.phi(I64, &[(&lane, &fast_end), (&wide, &slow_end)]);
        let miss = blk.phi(I1, &[("false", &fast_end), (&undef, &slow_end)]);
        Ok(Some((value, miss)))
    };
    if pair_key {
        // The key holds no reference: only the object is rooted across it.
        crate::rooting::with_operands_rooted_across(
            ctx,
            &[object],
            &[index],
            |ctx| super::int_or_miss::lower_pair_key(ctx, index),
            |ctx, values, (key, miss)| body(ctx, &values[0], &Lane::Wide(key), Some(&miss)),
        )
    } else {
        with_receiver_and_key(ctx, object, index, |ctx, boxed, key| {
            body(ctx, boxed, key, None)
        })
    }
}
