//! wpfacts slice 2: the zero-guard tier (design §5.1), the consumer of the
//! whole-program facts at a field access.
//!
//! A field read, write or update `e.f` whose receiver `e` is a binding (a
//! local, or `this`) that the facts prove holds only instances of
//! prefix-stable classes (F3, F4), where `f` is a definite data birth field in
//! every one of them (F1', F3), lowers to a bare fixed-offset load/store (§3.7
//! case 1, every class has `f` at one slot), or, when the classes disagree on
//! the slot, to a select over their class ids, each arm a fixed offset (§3.7
//! case 2; the ids are constants of the compile, nothing is learned). No
//! receiver test (unless the binding can also hold null/undefined: then the
//! site keeps that one test, and its miss arm is the complete site operation,
//! which throws), no ShapeId compare, no miss call.
//!
//! The receiver facts come from the whole-program solve (`locals`,
//! `this_of`, and, for a receiver that is itself a field read, the field's
//! holder facts `FactsField::classes`).
//! The GC write barrier stays for stores that can carry a pointer (F2 decides
//! which can); the raw-f64 lane discipline stays for stores into an F64 lane.
//!
//! Decision 150: a proof is GUARDED when the binding can also hold values
//! outside its class set (`FactsRecv::checked`: ⊤ from interpreted or
//! unmodeled code, other objects, primitives). Interpreted code is no
//! guard (owner rule 2026-11-29: it writes no prototype member). A guarded
//! read tests what the proof needs at the site (the receiver test; the class
//! id against the set) and its miss arm is the site's complete generic
//! operation, lowered without the facts; it rejoins the hit arm. Guarded
//! proofs serve reads only; stores, updates, number-context raw reads and
//! the F6 element proof stay on their checked routes.
//!
//! Every proof is cross-checked against codegen's own layout
//! (`class_field_global_index`): a disagreement means no elision.
//!
//! Every elision records its proof: with `PERRY_FACTS_DUMP` set, one line per
//! elided site goes to `<dump>.elisions`; in a `PERRY_CHECK_CONTRACTS=1` or
//! `PERRY_VERIFY_FACTS=1` build (`verify_facts`) each elided site calls
//! `perry_wpfacts_check_field` (perry-runtime `wpfacts_check.rs`), which
//! re-derives class, slot and kind from the object and aborts, naming the
//! site, on a mismatch.

use crate::expr::record_value::FactsRecord;
use anyhow::Result;
use perry_hir::Expr;

use crate::nanbox::POINTER_MASK_I64;
use crate::native_value::{BoundsState, BufferAccessMode, LoweredValue, NativeRep, SemanticKind};
use crate::types::{DOUBLE, I8, I32, I64};

use super::{FnCtx, lower_expr};

/// `perry_wpfacts_check_field` flag bits (perry-runtime `wpfacts_check.rs`).
pub(crate) const WPF_STORE: u32 = 1;
pub(crate) const WPF_NULLABLE: u32 = 2;
pub(crate) const WPF_RAW_F64: u32 = 4;
/// The key may be absent (`FieldProof::maybe_absent`): the read's hole
/// compare is part of the claim, so a hole at the slot is no false slot.
pub(crate) const WPF_MAYBE_ABSENT: u32 = 8;

/// Kind-mask bits (`perry_wpfacts::KindFact::mask`).
pub(super) const K_NUM: u16 = 1;
/// The contract section's one Boolean bit (`KindFact::mask` folds `false`
/// into it).
const K_TRUE: u16 = 4;
const K_NULL: u16 = 8;
const K_UNDEF: u16 = 16;
const K_OBJ: u16 = 128;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    Get,
    Set,
    Update,
}

/// What one elided site relies on.
#[derive(Clone, Debug)]
pub(crate) struct FieldProof {
    pub class_ids: Vec<u32>,
    pub class_names: Vec<String>,
    /// The slot of the first class; [`FieldProof::slots`] has every class's.
    pub slot: u32,
    /// The slot per class, aligned with `class_ids` (case 2 when they differ).
    pub slots: Vec<u32>,
    /// The binding can also hold null/undefined: the receiver test stays.
    pub nullable: bool,
    /// F2: the union of the field's kinds over the class set.
    pub kind_mask: u16,
    /// F6 over the whole set.
    pub ta_stable: bool,
    /// F6 element kind, the same for the whole set.
    pub ta_kind: Option<u8>,
    /// Every class's birth lane at the slot is `F64` and the field only ever
    /// holds Numbers: the slot always holds a canonical double.
    pub raw_f64: bool,
    /// The field only ever holds Numbers (F2 is exactly Number), the read is
    /// guard-free and the receiver is a heap object: the read is a Number,
    /// and the slot's word is that Number's raw double (a Number has one
    /// encoding), on a boxed slot as on an `F64` lane.
    pub number: bool,
    /// Some class's birth lane at the slot is `F64`: a store keeps the
    /// raw-slot discipline.
    pub any_f64_lane: bool,
    /// The binding the proof is about (`local 12`, `this of fn 7`).
    pub binding: String,
    /// The binding can hold values outside `class_ids`: the site compares
    /// the receiver's class id (decision 150, 5b case 2).
    pub checked: bool,
    /// The key is declared or reserved in some receiver class: present only
    /// once stored, so the load is followed by the hole compare, whose miss
    /// is the site's complete generic operation.
    pub maybe_absent: bool,
    /// The read is a value of representation `Arr` (DESIGN-p4l1 §3.2): the
    /// join, over the class set, of what the field holds
    /// (`FactsField::rep`). `None` when some class's field may hold
    /// anything but plain program Arrays, and for a guarded or possibly
    /// absent read, whose value may come from elsewhere.
    pub array: Option<crate::codegen::FactsArrRep>,
    /// The field's Number representation over the class set (I32 at rest,
    /// PR A: wpfacts `FieldFacts::rep` F64 or I32, joined): `None` when
    /// some class's field may hold anything but Numbers, and for a guarded
    /// or possibly absent read. PR A consumes it only in check mode.
    pub num_rep: Option<crate::codegen::FactsRep>,
    /// −0 tolerance (PR D): some class's field may hold a `-0` no use
    /// observes (`ElisionFacts::zero_tolerant_fields`); the field-rep
    /// witness admits it.
    pub num_zero_ok: bool,
    /// Every class's field holds only Booleans
    /// (`ElisionFacts::boolean_fields`): an unguarded read is `true` or
    /// `false` (`expr::booleans`).
    pub booleans: bool,
    /// Every class's field holds only `true`, `false`, `undefined` or `null`
    /// (`ElisionFacts::nullish_boolean_fields`): the truthiness of an
    /// unguarded read is `word == TAG_TRUE` (`expr::booleans`).
    pub nullish_booleans: bool,
}

impl FieldProof {
    /// Every class holds the field at one slot (§3.7 case 1).
    pub(crate) fn agrees(&self) -> bool {
        self.slots.iter().all(|s| *s == self.slot)
    }

    /// The site tests the proof at run time and has a generic miss arm.
    pub(crate) fn guarded(&self) -> bool {
        self.checked || self.maybe_absent
    }

    /// BARRIER1 (a): no write anywhere puts a heap pointer in the slot. F2 is
    /// a fact about the SLOT, not the stored value: the union over every
    /// write of every unit to the field of every object of the class (birth
    /// stores, later stores, computed-key stores that may name the key), and
    /// ⊤ (`0xffff`) when an object escapes to code the solver does not see
    /// (interpreted code, reflection it does not model). A non-definite
    /// field adds `undefined` (the slot's birth word). The kinds admitted
    /// are the ones no encoding makes a heap reference: Number (an inline
    /// double or int32), Boolean, null, undefined. String, BigInt, Symbol
    /// and object can be heap words; an unknown bit (or 0, no claim
    /// recorded) is taken as "may".
    pub(crate) fn slot_pointer_free(&self) -> bool {
        self.kind_mask != 0 && self.kind_mask & !(K_NUM | K_TRUE | K_NULL | K_UNDEF) == 0
    }

    /// BARRIER1 (b): the value test a store into the slot needs in front of
    /// the barrier (see [`super::StoredValue`]).
    pub(crate) fn stored_value(&self) -> super::StoredValue {
        let m = self.kind_mask;
        if m == K_OBJ {
            super::StoredValue::HeapPointer
        } else if m & K_OBJ != 0 && m & !(K_OBJ | K_TRUE | K_NULL | K_UNDEF) == 0 {
            super::StoredValue::ObjectOrPrimitive
        } else {
            super::StoredValue::Any
        }
    }

    pub(crate) fn fact_ids(&self, property: &str) -> String {
        self.class_names
            .iter()
            .map(|c| format!("F3:{c} prefix_stable,F1':{c}.{property} definite,F2:{c}.{property}"))
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// `PERRY_FACTS_ELIDE_TRACE=1`: one stderr line per elided site at compile
/// time (diagnostics).
fn trace_enabled() -> bool {
    use std::sync::OnceLock;
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var("PERRY_FACTS_ELIDE_TRACE").as_deref() == Ok("1"))
}

/// The receiver facts of `object`, when it is a binding the facts answer for.
pub(super) fn receiver(
    ctx: &FnCtx<'_>,
    object: &Expr,
) -> Option<(crate::codegen::FactsRecv, String)> {
    if ctx.wpfacts.is_empty() || ctx.wpfacts_off {
        return None;
    }
    match object {
        Expr::LocalGet(id) => {
            // A scalar-replaced or POD local is not an object at all.
            if ctx.scalar_replaced.contains_key(id) || ctx.pod_records.contains_key(id) {
                return None;
            }
            ctx.wpfacts.locals.get(id).map(|r| {
                crate::facts_consumed::used();
                crate::verify_facts::consumed(
                    crate::verify_facts::Fact::Receiver,
                    || serde_json::json!({"classes":r.class_ids,"nullable":r.nullable,"guarded":r.checked}),
                );
                (r.clone(), format!("local {id}"))
            })
        }
        Expr::This => {
            if ctx.is_static_class_this(object) {
                return None;
            }
            let top = ctx.this_stack.last()?;
            let (_, fid) = ctx.wpfacts_this.iter().rev().find(|(s, _)| s == top)?;
            ctx.wpfacts.this_of.get(fid).map(|r| {
                crate::facts_consumed::used();
                crate::verify_facts::consumed(
                    crate::verify_facts::Fact::Receiver,
                    || serde_json::json!({"classes":r.class_ids,"nullable":r.nullable,"guarded":r.checked}),
                );
                (r.clone(), format!("this of fn {fid}"))
            })
        }
        // Holder facts: a read of a field of an unchecked proven receiver
        // holds, in every class of that receiver, only instances of the
        // field's classes (or null/undefined): their union is this value's
        // receiver fact. No guard: an unchecked receiver needs none, and a
        // field with ⊤ or interpreted writers has no classes.
        Expr::PropertyGet {
            object: inner,
            property,
            ..
        } => {
            let private = property.starts_with('#');
            let (r, binding) = if private {
                let p = super::private_facts::prove(ctx, inner, property, Access::Get)?;
                let class_ids = p.class_ids;
                (
                    crate::codegen::FactsRecv {
                        class_ids,
                        nullable: false,
                        checked: false,
                    },
                    p.binding,
                )
            } else {
                receiver(ctx, inner)?
            };
            if r.checked || r.class_ids.is_empty() {
                return None;
            }
            let mut class_ids: Vec<u32> = Vec::new();
            let mut nullable = false;
            for &cid in &r.class_ids {
                let f = if private {
                    super::private_facts::row(ctx, cid, property)
                } else {
                    ctx.wpfacts.field(cid, property)
                }?;
                crate::verify_facts::consumed(
                    crate::verify_facts::Fact::HolderClasses,
                    || serde_json::json!({"holder":cid,"key":property,"classes":f.classes,"nullable":f.nullable}),
                );
                if f.reserved || f.classes.is_empty() {
                    return None;
                }
                class_ids.extend_from_slice(&f.classes);
                nullable |= f.nullable;
            }
            class_ids.sort_unstable();
            class_ids.dedup();
            Some((
                crate::codegen::FactsRecv {
                    class_ids,
                    nullable,
                    checked: false,
                },
                format!("field {property} of {binding}"),
            ))
        }
        _ => None,
    }
}

/// The join of the field `property`'s representation over the classes
/// `class_ids`, when it is `Arr` in each (`FieldProof::array`).
fn class_set_array(
    ctx: &FnCtx<'_>,
    class_ids: &[u32],
    property: &str,
) -> Option<crate::codegen::FactsArrRep> {
    use crate::codegen::{FactsArrRep, FactsRep};
    let mut out: Option<FactsArrRep> = None;
    for &cid in class_ids {
        let f = ctx.wpfacts.field(cid, property)?;
        let FactsRep::Arr(r) = f.rep else {
            return None;
        };
        if f.declared || f.reserved {
            return None;
        }
        out = Some(out.map_or(r, |o| FactsArrRep::join(o, r)));
    }
    out
}

/// The join of the field `property`'s Number representation (F64 or I32)
/// over the classes `class_ids`, when it is one in each (I32 at rest).
fn class_set_number(
    ctx: &FnCtx<'_>,
    class_ids: &[u32],
    property: &str,
) -> Option<crate::codegen::FactsRep> {
    use crate::codegen::FactsRep;
    let mut out: Option<FactsRep> = None;
    for &cid in class_ids {
        let f = ctx.wpfacts.field(cid, property)?;
        if f.declared || f.reserved || !matches!(f.rep, FactsRep::F64 | FactsRep::I32) {
            return None;
        }
        out = Some(match (out, f.rep) {
            (Some(FactsRep::I32), FactsRep::I32) | (None, FactsRep::I32) => FactsRep::I32,
            _ => FactsRep::F64,
        });
    }
    out
}

/// The representation of the value `object.property` reads, when the facts
/// give it `Arr` (DESIGN-p4l1 §3.2, §4.2): `object` is an unchecked proven
/// receiver, no interpreted code can run, and in every class it may be the
/// field holds only plain program Arrays for the object's whole life. It
/// is `FieldProof::array` without the proof's slot: the field's value is
/// the same whichever way the read is lowered.
pub(crate) fn field_array(
    ctx: &FnCtx<'_>,
    object: &Expr,
    property: &str,
) -> Option<crate::codegen::FactsArrRep> {
    if property.starts_with('#') {
        return super::private_facts::prove(ctx, object, property, Access::Get)?.array;
    }
    let (r, _) = receiver(ctx, object)?;
    if r.checked {
        return None;
    }
    class_set_array(ctx, &r.class_ids, property)
}

/// FVA: the class ids the facts prove a call's receiver to be one of (an
/// unchecked binding, no interpreted code), and whether it may also be
/// null or undefined (then the site keeps that receiver test, as a read
/// does). A virtual call over them is the T0set read shape.
pub(crate) fn proven_receiver_classes(ctx: &FnCtx<'_>, object: &Expr) -> Option<(Vec<u32>, bool)> {
    let (r, _) = receiver(ctx, object)?;
    (!r.checked && !r.class_ids.is_empty())
        .then(|| (r.class_ids, r.nullable && !tested_in_block(ctx, object)))
}

/// The facts resolve `property` at every receiver of the call of `member` to the
/// method the receiver's class declares (`ElisionFacts::closed_methods`).
pub(crate) fn closed_methods(ctx: &FnCtx<'_>, member: &Expr, property: &str) -> bool {
    let Expr::PropertyGet { byte_offset, .. } = member else {
        return false;
    };
    !ctx.wpfacts_off
        && ctx
            .wpfacts
            .closed_methods
            .contains(&(*byte_offset, property.to_string()))
}

/// POLYCALL2: the method symbol the facts resolve `property` to for receivers
/// of class `cid` at the call of `member` (`ElisionFacts::class_method_calls`).
pub(crate) fn class_method_target<'a>(
    ctx: &'a FnCtx<'_>,
    member: &Expr,
    property: &str,
    cid: u32,
) -> Option<&'a str> {
    let Expr::PropertyGet { byte_offset, .. } = member else {
        return None;
    };
    if ctx.wpfacts_off {
        return None;
    }
    let targets = &ctx
        .wpfacts
        .class_method_calls
        .get(&(*byte_offset, property.to_string()))?
        .targets;
    let at = targets.binary_search_by_key(&cid, |(c, ..)| *c).ok()?;
    Some(targets[at].1.as_str())
}

/// R-ABSENT-ARM: the receiver classes that lack `property` at the call of
/// `member` for their instances' life, beside classes with a method
/// (`ClassMethodCall::absent`); empty where the facts name none.
pub(crate) fn class_method_absent(ctx: &FnCtx<'_>, member: &Expr, property: &str) -> Vec<u32> {
    let Expr::PropertyGet { byte_offset, .. } = member else {
        return Vec::new();
    };
    if ctx.wpfacts_off {
        return Vec::new();
    }
    ctx.wpfacts
        .class_method_calls
        .get(&(*byte_offset, property.to_string()))
        .map_or_else(Vec::new, |call| call.absent.clone())
}

/// Whether every class is named, the body of each class, and the classes without the method.
pub(crate) type MethodSwitch = (bool, Vec<(u32, String, crate::DirectAbi)>, Vec<u32>);

/// R5: the whole receiver of the call of `member`, where the facts name a
/// body for every value it may hold (`ElisionFacts::class_method_calls`), or
/// say that its class lacks the method (the third answer, the absent classes),
/// whatever expression it is and whether or not this module knows the
/// classes. `None`: another value may reach it, or it is no object (a
/// scalar-replaced binding, a static method's `this`).
pub(crate) fn class_method_switch(
    ctx: &FnCtx<'_>,
    object: &Expr,
    member: &Expr,
    property: &str,
) -> Option<MethodSwitch> {
    let Expr::PropertyGet { byte_offset, .. } = member else {
        return None;
    };
    if ctx.wpfacts_off
        || !perry_hir::method_call::named_site(property, *byte_offset)
        || ctx.is_static_class_this(object)
        || scalar_receiver(ctx, object)
    {
        return None;
    }
    let call = ctx
        .wpfacts
        .class_method_calls
        .get(&(*byte_offset, property.to_string()))?;
    let nullish = call.nullish?;
    (!call.targets.is_empty()).then(|| {
        (
            nullish && !tested_in_block(ctx, object),
            call.targets.clone(),
            call.absent.clone(),
        )
    })
}

pub(crate) fn receiver_checked(ctx: &FnCtx<'_>, object: &Expr) {
    if crate::verify_facts::enabled()
        && let Some((r, _)) = receiver(ctx, object)
    {
        crate::verify_facts::covered(
            crate::verify_facts::Fact::Receiver,
            || serde_json::json!({"classes":r.class_ids,"nullable":r.nullable,"guarded":r.checked}),
        );
    }
}

/// FVA 3.4: the facts prove class `cid`'s own static `key` holds its
/// definition for the program's life (no write, no escape of the class
/// object, no interpreted code).
pub(crate) fn proves_static(ctx: &FnCtx<'_>, cid: u32, key: &str) -> bool {
    let proved = !ctx.wpfacts_off && facts_static(&ctx.wpfacts, cid, key);
    if proved {
        crate::verify_facts::consumed(
            crate::verify_facts::Fact::Static,
            || serde_json::json!({"class":cid,"key":key}),
        );
        crate::facts_consumed::used();
    }
    proved
}

/// The whole-program half of [`proves_static`], from the facts alone (the
/// LIFE census resolves a static call by it): no interpreted code, and the
/// facts list `key` among class `cid`'s own statics that hold their
/// definition.
pub(crate) fn facts_static(facts: &crate::codegen::ElisionFacts, cid: u32, key: &str) -> bool {
    facts
        .class_statics
        .get(&cid)
        .is_some_and(|ks| ks.iter().any(|k| k == key))
}

/// The class id of a receiver the facts prove one of their classes: one
/// load of its header word (the read shape's `select_by_class` load). A
/// `nullable` receiver tests its tag first and gives 0 when it is nullish
/// (no class id is 0).
pub(crate) fn emit_class_id(ctx: &mut FnCtx<'_>, recv_box: &str, nullable: bool) -> String {
    let load = |ctx: &mut FnCtx<'_>| {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(recv_box);
        let biased = blk.sub(
            I64,
            &bits,
            &(super::receiver_range::RECEIVER_BIAS as i64).to_string(),
        );
        let hdr = super::receiver_range::emit_field_ptr(blk, &biased, 0);
        blk.load(I32, &hdr)
    };
    if !nullable {
        return load(ctx);
    }
    let is_obj = {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(recv_box);
        let top16 = blk.lshr(I64, &bits, "48");
        blk.icmp_eq(I64, &top16, crate::nanbox::POINTER_TAG_TOP16_I64)
    };
    let from = ctx.block().label.clone();
    let load_idx = ctx.new_block("proven_recv.class_id");
    let join_idx = ctx.new_block("proven_recv.join");
    let load_label = ctx.block_label(load_idx);
    let join_label = ctx.block_label(join_idx);
    ctx.block().cond_br(&is_obj, &load_label, &join_label);
    ctx.current_block = load_idx;
    let cid = load(ctx);
    let loaded = ctx.block().label.clone();
    ctx.block().br(&join_label);
    ctx.current_block = join_idx;
    ctx.block().phi(
        I32,
        &[(cid.as_str(), loaded.as_str()), ("0", from.as_str())],
    )
}

/// A local that is never reassigned in this function holds one value for
/// the whole body, so once an earlier access in the CURRENT basic block
/// passed its receiver test (whose other arm does not return), every later
/// access in that block sees an object. `this` never changes either.
fn stable_binding(ctx: &FnCtx<'_>, object: &Expr) -> Option<i64> {
    match object {
        Expr::LocalGet(id)
            if !ctx.reassigned_locals.contains(id)
                && !ctx.boxed_vars.contains(id)
                && !ctx.closure_captures.contains_key(id) =>
        {
            Some(*id as i64)
        }
        _ => None,
    }
}

/// After a receiver test passed in the current block: later accesses of the
/// same stable binding in this block see an object.
pub(crate) fn note_tested(ctx: &mut FnCtx<'_>, object: &Expr) {
    if let Some(b) = stable_binding(ctx, object) {
        let blk = ctx.current_block;
        ctx.wpfacts_tested.push((b, blk));
    }
}

pub(crate) fn tested_in_block(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    stable_binding(ctx, object).is_some_and(|b| {
        ctx.wpfacts_tested
            .iter()
            .any(|&(t, blk)| t == b && blk == ctx.current_block)
    })
}

/// A number-context read (`lower_raw_f64_class_field_get_for_number_context`,
/// `expr_produces_canonical_raw_f64`, `is_numeric_expr`): the facts prove the
/// field only ever holds Numbers, so [`try_lower_get`] yields the slot's
/// word, which is the Number's canonical double.
pub(crate) fn proves_number(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    let Expr::PropertyGet {
        object, property, ..
    } = expr
    else {
        return false;
    };
    known_number(ctx, expr) || prove(ctx, object, property, Access::Get).is_some_and(|p| p.number)
}

/// R-KNOWN-READ: the read gives one Number whenever it completes.
pub(crate) fn known_number(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::PropertyGet { object, property, byte_offset, .. }
            if known_read(ctx, object, property, *byte_offset).is_some_and(|(v, _)| v.is_some())
    )
}

/// The receiver is not a heap object: a scalar-replaced local, or `this` of
/// a constructor inlined into one. Its reads take the scalar slot route in
/// `property_get`, not [`try_lower_get`], so the proof does not select them.
pub(crate) fn scalar_receiver(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    match object {
        Expr::LocalGet(id) => ctx.scalar_replaced.contains_key(id),
        Expr::This => !ctx.scalar_ctor_target.is_empty(),
        _ => false,
    }
}

/// The local class of class id `cid` (its own name, not an alias).
pub(crate) fn class_name_of(ctx: &FnCtx<'_>, cid: u32) -> Option<String> {
    ctx.classes
        .iter()
        .find(|(name, c)| c.id == cid && c.name == **name)
        .map(|(name, _)| name.clone())
}

/// The whole-program half of a field read's proof, from the facts alone:
/// the receiver binding's class set is known and small, and in every class
/// the key is a birth data field. `prove` gates on it before it consults
/// codegen's own layout; the parameter fate (`life_fate`) asks it alone, so
/// a read the fate calls code-free is a read `prove` admits on the same
/// predicate. `Ok(true)`: the read is a bare load with no run-time test and
/// no miss arm (unchecked binding, no interpreted code, every class's field
/// definite); `Ok(false)`: proven only behind a guard or a hole compare,
/// whose miss arm is the generic operation (it may run code). `Err`: not
/// proven, with `prove`'s refusal reason.
pub(crate) fn facts_read(
    facts: &crate::codegen::ElisionFacts,
    recv: &crate::codegen::FactsRecv,
    property: &str,
) -> Result<bool, &'static str> {
    if property.starts_with('#') {
        return Err("private key requires private-element semantics");
    }
    if recv.class_ids.is_empty() {
        return Err("receiver class set is empty or exceeds four classes");
    }
    // Past four classes the site would emit code per class (the class-id
    // compares of a guarded receiver, the select of disagreeing slots).
    // An unguarded receiver whose classes all hold the key at one slot
    // emits none of it, whatever the class count: the read is the one
    // fixed-offset load (PVN-08: a base-class method of eight subclasses).
    let unguarded = !recv.checked;
    let mut one_slot: Option<Option<u32>> = None;
    let mut bare = unguarded;
    for &cid in &recv.class_ids {
        let f = facts
            .field(cid, property)
            .ok_or("key is not a definite data birth field of every receiver class")?;
        bare &= !f.declared && !f.reserved;
        match one_slot {
            None => one_slot = Some(Some(f.slot)),
            Some(Some(s)) if s != f.slot => one_slot = Some(None),
            _ => {}
        }
    }
    if recv.class_ids.len() > 4 && !(unguarded && matches!(one_slot, Some(Some(_)))) {
        return Err("receiver class set is empty or exceeds four classes");
    }
    Ok(bare)
}

/// The whole-program half of a field store's (or update's) proof: the read
/// rule ([`facts_read`]), and the receiver is not guarded and no
/// interpreted code runs (a guarded proof is read-only: decision 150). The
/// one predicate `prove` gates stores on, and the LIFE fate's store question
/// (`life_census::CodegenProof::store`). An accessor key is never a birth
/// data field of the facts, so a setter is refused by the read rule.
pub(crate) fn facts_store(
    facts: &crate::codegen::ElisionFacts,
    recv: &crate::codegen::FactsRecv,
    property: &str,
) -> Result<(), &'static str> {
    facts_read(facts, recv, property)?;
    if recv.checked {
        return Err("guarded field proof is read-only; store/update needs checked semantics");
    }
    // R-HOLES-TRAIL: an add of the key may come while an earlier key is
    // absent; the checked route orders it (`FactsField::adds_past_hole`).
    if recv
        .class_ids
        .iter()
        .any(|&cid| facts.field(cid, property).is_some_and(|f| f.adds_past_hole))
    {
        return Err("an add of the key may pass an absent earlier key: checked route orders it");
    }
    Ok(())
}

/// Quiet sites (`crate::quiet`): the store `object.property = v` runs no
/// program code. The facts' store rule ([`facts_store`]) on the receiver
/// binding: every class it may hold has `property` as a definite data
/// birth field (an accessor key is never one), unguarded, no interpreted
/// code. A scalar-replaced local is no object at all: its store writes a
/// slot of the frame. Asks only; consumes no fact.
pub(crate) fn quiet_store(ctx: &FnCtx<'_>, object: &Expr, property: &str) -> bool {
    if let Expr::LocalGet(id) = object
        && ctx.scalar_replaced.contains_key(id)
    {
        return true;
    }
    if ctx.wpfacts.is_empty() || ctx.wpfacts_off {
        return false;
    }
    let recv = match object {
        Expr::LocalGet(id) if !ctx.pod_records.contains_key(id) => ctx.wpfacts.locals.get(id),
        Expr::This if !ctx.is_static_class_this(object) => ctx.this_stack.last().and_then(|top| {
            let (_, fid) = ctx.wpfacts_this.iter().rev().find(|(s, _)| s == top)?;
            ctx.wpfacts.this_of.get(fid)
        }),
        _ => None,
    };
    recv.is_some_and(|r| facts_store(&ctx.wpfacts, r, property).is_ok())
}

/// The slot of `property` on every instance of class `cid`, when the class
/// is a static family born on its family layout (D-CG1: one layout per
/// family class, fixed at compile time; `new_alloc::class_born_on_family`).
/// `Ok(None)`: not a family. `Err`: a family that does not hold the key, or
/// a constructor-argument variant of it that holds it at another slot.
pub(crate) fn family_slot(
    ctx: &FnCtx<'_>,
    cid: u32,
    property: &str,
) -> Result<Option<u32>, &'static str> {
    let Some(fam) = ctx.program_layouts.families.get(&cid) else {
        return Ok(None);
    };
    let at = |keys: &[(crate::layout_families::FamilyKey, u32)]| {
        keys.iter()
            .find(|(k, _)| *k == property || k.is_private() && k.spelling() == property)
            .map(|(_, s)| *s)
    };
    if !facts_chain_is_family_chain(ctx, cid) {
        return Err("the facts' parent chain differs from the family's");
    }
    let idx = at(&fam.keys).ok_or("the family layout does not hold the key")?;
    if fam.variants.iter().any(|v| at(&v.keys) != Some(idx)) {
        return Err("a family variant holds the key at another slot");
    }
    Ok(Some(idx))
}

/// LAYOUT2 (facts-parent check): a family's parent edge comes from syntax
/// (`layout_families::parents`); the runtime admits a birth on the family
/// layout only when the class's runtime parent is the layout's, else the
/// object is born keyless. A direct slot access needs every instance born on
/// the family, so the facts' parent chain of the class (what the heritage
/// really evaluates to: `ElisionFacts::class_ancestors`) must be the family's
/// parent chain. A builtin parent (a reserved id) has no class template, so
/// it ends the family chain without an entry.
fn facts_chain_is_family_chain(ctx: &FnCtx<'_>, cid: u32) -> bool {
    let families = &ctx.program_layouts.families;
    let mut chain = Vec::new();
    let mut c = cid;
    let mut rooted = false;
    while let Some(fam) = families.get(&c) {
        let p = fam.parent_class_id;
        if p == 0 {
            rooted = true;
            break;
        }
        if p >= 0xFFFF_0000 {
            break;
        }
        if chain.len() > 64 || chain.contains(&p) {
            return false;
        }
        chain.push(p);
        c = p;
    }
    let facts: &[u32] = ctx
        .wpfacts
        .class_ancestors
        .get(&cid)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if rooted {
        facts == chain.as_slice()
    } else {
        // The walk stopped at a builtin parent or at a parent with no family
        // of its own: the family describes the chain up to it.
        facts.starts_with(&chain)
    }
}

/// `object` is the instance a constructor is initializing: `this` of the
/// standalone constructor being lowered (`FnCtx::ctor_receiver`), of an
/// inlined `new C(...)` body (`FnCtx::inline_new_leaf`) or of an arrow of a
/// derived constructor, whose `super(...)` may inline the parent's body.
fn constructor_receiver(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    if !matches!(object, Expr::This) {
        return false;
    }
    let Some(top) = ctx.this_stack.last() else {
        return false;
    };
    ctx.inline_new_leaf.iter().any(|(slot, _)| slot == top)
        || ctx
            .ctor_receiver
            .as_ref()
            .is_some_and(|(slot, _)| slot == top)
        || ctx.lexical_this_uses_derived_binding.is_some()
}

/// The zero-guard proof for `object.property`, if the facts give one.
pub(crate) fn prove(
    ctx: &FnCtx<'_>,
    object: &Expr,
    property: &str,
    access: Access,
) -> Option<FieldProof> {
    if property.starts_with('#') {
        return super::private_facts::prove(ctx, object, property, access);
    }
    // Inside an element-shape fast clone a tracked read belongs to its loop
    // fact (`element_shape_loop_fact_for_property_get`). The clone's element
    // binding (`const o = a[i]`) is virtual and binds no slot, so a proof here
    // would lower `o` itself and read undefined. Not a fallback: the loop
    // fact lowers the read.
    if crate::expr::element_shape_loop_fact_for_property_get(ctx, object, property).is_some() {
        return None;
    }
    let (mut recv, binding) = receiver(ctx, object).or_else(|| {
        crate::fallback_diag::refuse("receiver has no prefix-stable binding proof");
        None
    })?;
    let admitted = match access {
        Access::Get => facts_read(&ctx.wpfacts, &recv, property).map(|_| ()),
        Access::Set | Access::Update => facts_store(&ctx.wpfacts, &recv, property),
    };
    if let Err(why) = admitted {
        crate::fallback_diag::refuse(why);
        return None;
    }
    let checked = recv.checked;
    if recv.nullable && tested_in_block(ctx, object) {
        recv.nullable = false;
    }
    // CLS D3: a plain store keeps the receiver test (nullish throws in the
    // complete `[[Set]]`, which is the test's miss arm); an update does not.
    if recv.nullable && access == Access::Update {
        crate::fallback_diag::refuse("nullable update receiver requires generic nullish semantics");
        return None;
    }
    let mut slot: Option<u32> = None;
    let mut maybe_absent = false;
    let mut kind_mask = 0u16;
    let mut ta_stable = true;
    let mut ta_kind: Option<Option<u8>> = None;
    let mut all_f64 = true;
    let mut any_f64 = false;
    let mut names = Vec::new();
    let mut slots = Vec::new();
    for &cid in &recv.class_ids {
        let f = ctx.wpfacts.field(cid, property).or_else(|| {
            crate::fallback_diag::refuse(
                "key is not a definite data birth field of every receiver class",
            );
            None
        })?;
        if f.declared {
            // A declared key lives at its family slot: the object is born on
            // the family layout and keeps it for life, so the program-wide
            // layout is the authority (the class may be another module's).
            // Stores add the key on the checked route.
            let fam_slot = match family_slot(ctx, cid, property) {
                Ok(s) => s,
                Err(why) => {
                    crate::fallback_diag::refuse(why);
                    return None;
                }
            };
            let Some(idx) = fam_slot.filter(|_| access == Access::Get) else {
                crate::fallback_diag::refuse(
                    "declared key: stores add it on the checked route; reads need the family",
                );
                return None;
            };
            maybe_absent = true;
            slot.get_or_insert(idx);
            slots.push(idx);
            kind_mask |= f.kind_mask;
            ta_stable = false;
            ta_kind = Some(None);
            all_f64 = false;
            names.push(format!("class#{cid}"));
            continue;
        }
        // D-CG1: a family class has one layout, its family layout, on which
        // every instance is born and which it keeps for life, so a read of a
        // birth field loads the family's slot: the class may be another
        // module's, the key a define key, or one the colouring moved, and a
        // subclass family keeps every inherited key at its parent's slot
        // (`layout_families::assign_slots`). A store to a birth field the
        // facts prove present (not reserved: no hole to fill, so the store
        // adds no key) writes the same family slot: the key is an own data
        // property there (OrdinarySet, ECMA-262 10.1.9.2 steps 2-3: an own
        // writable data property is set in place, no chain walk), unless a
        // completed shape holds a constant function at that slot (the
        // constant-function lane needs the checked store).
        if access == Access::Get || !f.reserved {
            match family_slot(ctx, cid, property) {
                Err(why) => {
                    crate::fallback_diag::refuse(why);
                    return None;
                }
                Ok(Some(idx)) => {
                    let name = class_name_of(ctx, cid);
                    if let Some(name) = name.as_deref() {
                        // A brand takes no slot, and a private field takes the
                        // one its family lists for it.
                        if super::property_get::class_has_evaluated_accessor(ctx, name) {
                            crate::fallback_diag::refuse(
                                "computed class layout refuses fixed-offset field access",
                            );
                            return None;
                        }
                    }
                    if access != Access::Get && crate::codegen::key_may_be_constfn_at(property, idx)
                    {
                        crate::fallback_diag::refuse(
                            "constant-function lane requires checked store",
                        );
                        return None;
                    }
                    // Every family slot is a boxed word (the hole until a
                    // store adds the key): no raw-f64 lane.
                    maybe_absent |= f.reserved;
                    slot.get_or_insert(idx);
                    slots.push(idx);
                    kind_mask |= f.kind_mask;
                    if f.reserved {
                        ta_stable = false;
                        ta_kind = Some(None);
                    } else {
                        ta_stable &= f.ta_stable;
                        ta_kind = match ta_kind {
                            None => Some(f.ta_kind),
                            Some(k) if k == f.ta_kind => Some(k),
                            Some(_) => Some(None),
                        };
                    }
                    all_f64 = false;
                    names.push(name.unwrap_or_else(|| format!("class#{cid}")));
                    continue;
                }
                Ok(None) => {}
            }
        }
        let name = class_name_of(ctx, cid);
        // An object-literal class another module declares: no parent, no
        // accessor, no private element, and a constructor that only stores
        // its keys (`ProgramLayouts::literal_keys`). Its birth rep is that
        // module's: a slot that only ever holds Numbers takes a canonical
        // double on a boxed and on an F64 lane; another store needs the rep.
        let foreign = if name.is_none() {
            ctx.program_layouts.literal_slot(cid, property)
        } else {
            None
        };
        if let Some(idx) = foreign {
            if idx != f.slot || f.reserved {
                crate::fallback_diag::refuse("facts slot disagrees with the literal's layout");
                return None;
            }
            if access != Access::Get
                && (f.kind_mask != K_NUM || crate::codegen::key_may_be_constfn_at(property, idx))
            {
                crate::fallback_diag::refuse("store to another module's literal needs its rep");
                return None;
            }
            slot.get_or_insert(idx);
            slots.push(idx);
            kind_mask |= f.kind_mask;
            ta_stable &= f.ta_stable;
            ta_kind = match ta_kind {
                None => Some(f.ta_kind),
                Some(k) if k == f.ta_kind => Some(k),
                Some(_) => Some(None),
            };
            all_f64 = false;
            any_f64 |= f.kind_mask == K_NUM;
            names.push(format!("class#{cid}"));
            continue;
        }
        let Some(name) = name else {
            crate::fallback_diag::refuse("receiver class is absent from codegen class metadata");
            if crate::fallback_diag::enabled() {
                let family = ctx.program_layouts.families.contains_key(&cid);
                crate::fallback_diag::refuse(&format!(
                    "receiver class is absent from codegen class metadata: class#{cid}{}",
                    if family { " (has a family layout)" } else { "" }
                ));
            }
            return None;
        };
        // Codegen's own layout must agree with the facts' birth slot.
        let idx = match crate::type_analysis::class_field_slot(ctx, &name, property) {
            Ok(idx) => idx,
            Err(why) => {
                crate::fallback_diag::refuse("class field has no codegen slot");
                if crate::fallback_diag::enabled() {
                    crate::fallback_diag::refuse(&format!(
                        "class field has no codegen slot: {why}; class {name}"
                    ));
                }
                return None;
            }
        };
        if idx != f.slot {
            crate::fallback_diag::refuse("facts slot disagrees with codegen layout");
            return None;
        }
        // A class without a family has no compiler-owned layout: it is born
        // keyless (`allocate_class_instance`, `perry_birth_class`) and a key
        // becomes an own property by the store that adds it, which a slot
        // write is not. The constructor's stores of `this` are those adding
        // stores (a birth key is stored there first); they take the checked
        // route. A store elsewhere overwrites a present key in place.
        if access != Access::Get && constructor_receiver(ctx, object) {
            crate::fallback_diag::refuse(
                "constructor store of a class without a family adds the key on the checked route",
            );
            return None;
        }
        // Private elements do not refuse the class: a brand takes no slot, and
        // `class_field_slot` has none for a field after a private one. No
        // ShapeId is compared here, so the shape they lead to does not matter.
        if super::property_get::class_has_evaluated_accessor(ctx, &name)
            || super::class_field_inline_guard::class_constructors_add_keys(ctx, &name)
        {
            crate::fallback_diag::refuse(
                "computed/growing class layout refuses fixed-offset field access",
            );
            return None;
        }
        if f.reserved {
            // The slot holds the hole until the constructor stores the key
            // (object model §3.2: presence is the slot word). A read pairs
            // the load with the hole compare; a store fills the hole, which
            // adds the key, on the checked route. A raw-f64 lane has no
            // hole word.
            if access != Access::Get
                || super::class_field_inline_guard::class_birth_slot_is_f64(ctx, &name, idx)
            {
                crate::fallback_diag::refuse(
                    "reserved key: stores add it on the checked route; reads need a boxed slot",
                );
                return None;
            }
            maybe_absent = true;
            slot.get_or_insert(idx);
            slots.push(idx);
            kind_mask |= f.kind_mask;
            ta_stable = false;
            ta_kind = Some(None);
            all_f64 = false;
            names.push(name);
            continue;
        }
        if access != Access::Get {
            let Some(keys_global) = ctx.class_keys_globals.get(&name) else {
                crate::fallback_diag::refuse(
                    "receiver class has no keys global for the constant-function lane",
                );
                return None;
            };
            if crate::codegen::slot_may_be_constfn(keys_global, idx) {
                crate::fallback_diag::refuse("constant-function lane requires checked store");
                return None;
            }
        }
        slot.get_or_insert(idx);
        slots.push(idx);
        kind_mask |= f.kind_mask;
        ta_stable &= f.ta_stable;
        ta_kind = match ta_kind {
            None => Some(f.ta_kind),
            Some(k) if k == f.ta_kind => Some(k),
            Some(_) => Some(None),
        };
        let lane = super::class_field_inline_guard::class_birth_slot_is_f64(ctx, &name, idx);
        all_f64 &= lane;
        any_f64 |= lane;
        names.push(name);
    }
    if maybe_absent {
        crate::verify_facts::consumed(
            crate::verify_facts::Fact::Presence,
            || serde_json::json!({"classes":recv.class_ids,"key":property}),
        );
    }
    if ta_stable {
        crate::verify_facts::consumed(
            crate::verify_facts::Fact::TypedOwner,
            || serde_json::json!({"classes":recv.class_ids,"key":property,"kind":ta_kind.flatten()}),
        );
    }
    let guarded = checked;
    // R-WORD-UNSTABLE: the selector's last class is its default arm, the
    // only arm that needs no identity.
    let unstable: Vec<bool> = recv
        .class_ids
        .iter()
        .map(|&c| ctx.program_layouts.word_unstable(c))
        .collect();
    let Some(order) = selector_order(&slots, &unstable, selector_sabotage()) else {
        crate::fallback_diag::refuse(
            "receiver classes without a class id hold the key at different slots",
        );
        return None;
    };
    let class_ids: Vec<u32> = order.iter().map(|&i| recv.class_ids[i]).collect();
    let names: Vec<String> = order.iter().map(|&i| names[i].clone()).collect();
    let slots: Vec<u32> = order.iter().map(|&i| slots[i]).collect();
    let slot = slots.first().copied().or(slot);
    let proof = FieldProof {
        class_ids,
        class_names: names,
        slot: slot.or_else(|| {
            crate::fallback_diag::refuse("receiver has no class");
            None
        })?,
        slots,
        nullable: recv.nullable,
        kind_mask,
        // A guarded read's value may come from its generic arm.
        ta_stable: ta_stable && !guarded,
        ta_kind: if guarded { None } else { ta_kind.flatten() },
        raw_f64: all_f64 && kind_mask == K_NUM && !guarded,
        number: kind_mask == K_NUM
            && !guarded
            && !maybe_absent
            && (all_f64 || !scalar_receiver(ctx, object)),
        any_f64_lane: any_f64,
        binding,
        checked,
        maybe_absent,
        array: if guarded || maybe_absent {
            None
        } else {
            class_set_array(ctx, &recv.class_ids, property)
        },
        num_rep: if guarded || maybe_absent {
            None
        } else {
            class_set_number(ctx, &recv.class_ids, property)
        },
        num_zero_ok: recv.class_ids.iter().any(|&c| {
            ctx.wpfacts
                .zero_tolerant_fields
                .contains(&(c, property.to_string()))
        }),
        booleans: !guarded
            && !maybe_absent
            && !ctx.wpfacts.boolean_fields.is_empty()
            && recv.class_ids.iter().all(|&c| {
                ctx.wpfacts
                    .boolean_fields
                    .contains(&(c, property.to_string()))
            }),
        nullish_booleans: !guarded
            && !maybe_absent
            && !ctx.wpfacts.nullish_boolean_fields.is_empty()
            && recv.class_ids.iter().all(|&c| {
                ctx.wpfacts
                    .nullish_boolean_fields
                    .contains(&(c, property.to_string()))
            }),
    };
    crate::verify_facts::field_consumed(&proof, property);
    Some(proof)
}

/// A stable id for one elided site (printed by the witness on a violation,
/// and the key of its `.elisions` line).
fn site_id(ctx: &mut FnCtx<'_>, property: &str) -> u64 {
    let n = ctx.wpfacts_sites;
    ctx.wpfacts_sites += 1;
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in ctx
        .source_function_slug
        .bytes()
        .chain(ctx.func.name.bytes())
        .chain(property.bytes())
        .chain(n.to_le_bytes())
    {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Record the elision (design 6.1): `<PERRY_FACTS_DUMP>.elisions`.
fn record(ctx: &FnCtx<'_>, site: u64, what: &str, property: &str, p: &FieldProof) {
    let line = format!(
        "E {site:#018x} {what} fn={} .{property} recv={} classes={:?} slot={} nullable={} kind_mask={:#x} raw_f64={} number={} proof={} facts={}\n",
        ctx.func.name,
        p.binding,
        p.class_names,
        if p.agrees() {
            p.slot.to_string()
        } else {
            format!("{:?}", p.slots)
        },
        p.nullable as u8,
        p.kind_mask,
        p.raw_f64 as u8,
        p.number as u8,
        if p.checked { "checked" } else { "unchecked" },
        p.fact_ids(property)
    );
    if trace_enabled() {
        eprint!("perry: wpfacts elide: {line}");
    }
    if let Some(dump) = std::env::var_os("PERRY_FACTS_DUMP") {
        let mut path = dump;
        path.push(".elisions");
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            use std::io::Write;
            let _ = f.write_all(line.as_bytes());
        }
    }
}

/// The witness's receiver set: every proven class id of the site, as one
/// private `[N x i32]` constant next to it (check builds only; the witness
/// admits a receiver by membership in the whole set, however many classes
/// the proof admits). Returns the address and count operands.
fn class_ids_operand(ctx: &mut FnCtx<'_>, ids: &[u32]) -> (String, String) {
    if ids.is_empty() {
        return ("0".to_string(), "0".to_string());
    }
    let ordinal = ctx.next_site();
    let global = ctx.site_global("perry_wpfacts_cids_", ordinal);
    let words: Vec<_> = ids.iter().map(|&c| format!("i32 {}", c as i32)).collect();
    ctx.typed_parse_rodata.push(format!(
        "@{global} = private constant [{} x i32] [{}], align 4",
        ids.len(),
        words.join(", ")
    ));
    (
        format!("ptrtoint (ptr @{global} to i64)"),
        ids.len().to_string(),
    )
}

/// The contract witness of one elided access (contract builds only).
pub(crate) fn emit_witness(
    ctx: &mut FnCtx<'_>,
    recv_box: &str,
    value: &str,
    property: &str,
    p: &FieldProof,
    flags: u32,
    site: u64,
) {
    if !crate::verify_facts::witnesses() {
        return;
    }
    crate::verify_facts::field_checked(p, property);
    let what = format!(
        "{site:#018x} {} .{property} classes={:?} class_ids={:?} slots={:?}",
        if flags & WPF_STORE != 0 {
            "store"
        } else {
            "read"
        },
        p.class_names,
        p.class_ids,
        p.slots
    );
    if crate::verify_facts::enabled() {
        let site_arg =
            crate::verify_facts::raw_site(ctx, "field", Some(property), &p.class_ids, &what);
        let (key, key_len) =
            crate::verify_facts::raw_bytes(ctx.strings.module_prefix(), property.as_bytes());
        let (cids, ncids) = class_ids_operand(ctx, &p.class_ids);
        let (triple, form) = (ctx.target_triple, p.form());
        let off_of = |s: u32| crate::target_layout::layout_key_off(triple, form, s).to_string();
        let (slot, off) = if p.agrees() {
            (p.slot.to_string(), off_of(p.slot))
        } else {
            let bits = ctx.block().bitcast_double_to_i64(recv_box);
            let biased = ctx.block().sub(
                I64,
                &bits,
                &(super::receiver_range::RECEIVER_BIAS as i64).to_string(),
            );
            (
                select_by_class(ctx, &biased, p, |s| s.to_string()),
                select_by_class(ctx, &biased, p, off_of),
            )
        };
        let flags = flags
            | if p.nullable { WPF_NULLABLE } else { 0 }
            | if p.raw_f64 && flags & WPF_STORE == 0 {
                WPF_RAW_F64
            } else {
                0
            }
            | if p.maybe_absent && flags & WPF_STORE == 0 {
                WPF_MAYBE_ABSENT
            } else {
                0
            };
        ctx.block().call(
            I32,
            "perry_verify_facts_field",
            &[
                (DOUBLE, recv_box),
                (DOUBLE, value),
                (I64, &key),
                (I64, &key_len),
                (I64, &cids),
                (I64, &ncids),
                (I32, &slot),
                (I32, &off),
                (I32, &(p.kind_mask as i32).to_string()),
                (I32, &flags.to_string()),
                (I64, &site_arg.pointer),
                (I64, site_arg.len.as_deref().unwrap()),
            ],
        );
        return;
    }
    let site_arg =
        crate::verify_facts::site_arg(ctx, &what, crate::verify_facts::Fact::Slot, &p.class_ids);
    let key_idx = ctx.strings.intern(property);
    let key_handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    let (cids, ncids) = class_ids_operand(ctx, &p.class_ids);
    // The slot names the key (F3); its byte offset is the address the
    // access used, which the witness reads.
    let (triple, form) = (ctx.target_triple, p.form());
    let off_of = |s: u32| crate::target_layout::layout_key_off(triple, form, s).to_string();
    let (slot, off) = if p.agrees() {
        (p.slot.to_string(), off_of(p.slot))
    } else {
        let bits = ctx.block().bitcast_double_to_i64(recv_box);
        let biased = ctx.block().sub(
            I64,
            &bits,
            &(super::receiver_range::RECEIVER_BIAS as i64).to_string(),
        );
        let slot = select_by_class(ctx, &biased, p, |s| s.to_string());
        (slot, select_by_class(ctx, &biased, p, off_of))
    };
    let blk = ctx.block();
    let key_box = blk.load(DOUBLE, &key_handle_global);
    let key_bits = blk.bitcast_double_to_i64(&key_box);
    let key_handle = blk.and(I64, &key_bits, POINTER_MASK_I64);
    let flags = flags
        | if p.nullable { WPF_NULLABLE } else { 0 }
        | if p.raw_f64 && flags & WPF_STORE == 0 {
            WPF_RAW_F64
        } else {
            0
        }
        | if p.maybe_absent && flags & WPF_STORE == 0 {
            WPF_MAYBE_ABSENT
        } else {
            0
        };
    // Not a GC leaf (the key list read can reach a collector through the
    // runtime's array-length helper): an ordinary, statepointed call.
    let _ = blk.call(
        I32,
        "perry_wpfacts_check_field",
        &[
            (DOUBLE, recv_box),
            (DOUBLE, value),
            (I64, &key_handle),
            (I64, &cids),
            (I64, &ncids),
            (I32, &slot),
            (I32, &off),
            (I32, &(p.kind_mask as i32).to_string()),
            (I32, &flags.to_string()),
            (I64, &site_arg),
        ],
    );
}

/// The slot pointer of a receiver known to be an object, addressed from the
/// receiver's biased value (`receiver_range`): the handle floor and the slot
/// offset fold into the load's displacement. (Masking the NaN-box with
/// `POINTER_MASK` instead lowers to `bzhi` with an 8-bit count register on
/// BMI2 targets, whose partial-register write makes the load wait on an
/// unrelated earlier value: binary-trees arena +8% cycles.)
pub(crate) fn emit_slot_ptr(
    ctx: &mut FnCtx<'_>,
    recv_box: &str,
    form: crate::target_layout::HeaderForm,
    slot: u32,
) -> String {
    let header = crate::target_layout::object_slot_base_bytes(ctx.target_triple, form) as i64;
    let blk = ctx.block();
    let obj_bits = blk.bitcast_double_to_i64(recv_box);
    let biased = blk.sub(
        I64,
        &obj_bits,
        &(super::receiver_range::RECEIVER_BIAS as i64).to_string(),
    );
    super::receiver_range::emit_field_ptr(blk, &biased, header + i64::from(slot) * 8)
}

/// The order of a proof's classes in its slot selector (R-WORD-UNSTABLE):
/// the classes told by their class id first, in their order, then the
/// word-unstable ones (`ProgramLayouts::word_unstable`). The selector's last
/// class is its default arm, and an arm whose slot is the default's is no
/// arm, so the word-unstable classes are never tested when they hold the key
/// at one slot: the proof says the receiver is one of the classes, and one
/// that carries none of the tested class ids reads that slot. `None` when
/// they hold it at different slots: nothing constant tells them apart, and
/// the site takes its complete generic operation.
///
/// `sabotage` (`PERRY_FACTS_SABOTAGE=wordsel`, negative control) puts the
/// word-unstable classes first and refuses nothing: their objects read the
/// default arm's slot, another class's.
pub(crate) fn selector_order(
    slots: &[u32],
    unstable: &[bool],
    sabotage: bool,
) -> Option<Vec<usize>> {
    let of = |want: bool| (0..slots.len()).filter(move |&i| unstable[i] == want);
    if sabotage {
        return Some(of(true).chain(of(false)).collect());
    }
    let mut held = of(true).map(|i| slots[i]);
    if let Some(first) = held.next()
        && held.any(|s| s != first)
    {
        return None;
    }
    Some(of(false).chain(of(true)).collect())
}

fn selector_sabotage() -> bool {
    static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("wordsel"))
}

/// `i32` `arm(slot)` of the receiver's class (§3.7 case 2): the header's
/// class id against the proof's class ids, constants of the compile. The
/// last class is the default arm: the proof says the receiver is one of
/// them. No arm is selected by a layout word: a class whose objects carry
/// no class id is word-unstable, and `prove` ([`selector_order`]) leaves
/// such classes to the default arm.
fn select_by_class(
    ctx: &mut FnCtx<'_>,
    biased: &str,
    p: &FieldProof,
    arm: impl Fn(u32) -> String,
) -> String {
    let n = p.class_ids.len();
    debug_assert!(
        selector_sabotage()
            || (0..n).all(|i| p.slots[i] == p.slots[n - 1]
                || !ctx.program_layouts.word_unstable(p.class_ids[i])),
        "a word-unstable class on a selector arm: {:?} {:?}",
        p.class_ids,
        p.slots
    );
    select_arms(ctx.block(), biased, &p.class_ids, &p.slots, arm)
}

fn select_arms(
    blk: &mut crate::block::LlBlock,
    biased: &str,
    class_ids: &[u32],
    slots: &[u32],
    arm: impl Fn(u32) -> String,
) -> String {
    let hdr = super::receiver_range::emit_field_ptr(blk, biased, 0);
    let cid = blk.load(I32, &hdr);
    let n = class_ids.len();
    let mut v = arm(slots[n - 1]);
    for i in (0..n - 1).rev() {
        if slots[i] == slots[n - 1] {
            continue;
        }
        let eq = blk.icmp_eq(I32, &cid, &class_ids[i].to_string());
        v = blk.select(crate::types::I1, &eq, I32, &arm(slots[i]), &v);
    }
    v
}

/// The slot pointer of an elided access: [`emit_slot_ptr`] when every class
/// agrees on the slot (case 1), else the slot selected by the receiver's
/// class id (case 2).
pub(crate) fn emit_proof_slot_ptr(ctx: &mut FnCtx<'_>, recv_box: &str, p: &FieldProof) -> String {
    if p.agrees() {
        return emit_slot_ptr(ctx, recv_box, p.form(), p.slot);
    }
    let header = crate::target_layout::object_slot_base_bytes(ctx.target_triple, p.form()) as i64;
    let biased = {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(recv_box);
        blk.sub(
            I64,
            &bits,
            &(super::receiver_range::RECEIVER_BIAS as i64).to_string(),
        )
    };
    let off = select_by_class(ctx, &biased, p, |s| (header + i64::from(s) * 8).to_string());
    let blk = ctx.block();
    let off64 = blk.sext(I32, &off, I64);
    let base = super::receiver_range::emit_field_ptr(blk, &biased, 0);
    blk.gep(I8, &base, &[(I64, &off64)])
}

/// The one receiver test of a proven access whose binding holds an object
/// or null/undefined (F4; NULLCALL1: a proven method call too). The test
/// is the tag compare the complete operation performs first; its nullish
/// edge is that complete read of `property`, which throws the TypeError
/// (`Cannot read properties of undefined (reading 'm')`, GetValue's
/// ToObject, 6.2.5.5 / 7.1.18) and so never returns: the arm ends in
/// `unreachable`, and every later access of the binding on this path sees
/// an object without testing again. Leaves the current block on the object
/// edge. `witness`: the read's check-mode claim on the nullish edge.
pub(crate) fn emit_nullish_throw_test(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    recv_box: &str,
    property: &str,
    byte_offset: u32,
    witness: Option<(&FieldProof, u64)>,
) {
    // The binding holds an object or null/undefined (F4). The one test
    // that stays sends null/undefined to the complete site operation,
    // which throws the TypeError and so never returns here: the arm ends
    // in `unreachable`, and every later access of the binding on this
    // path sees an object without testing again.
    crate::expr::calls::emit_call_location_at(ctx, byte_offset);
    let hit_idx = ctx.new_block("wpf.get.obj");
    let miss_idx = ctx.new_cold_block("wpf.get.nullish");
    let hit_label = ctx.block_label(hit_idx);
    let miss_label = ctx.block_label(miss_idx);
    let obj_bits = ctx.block().bitcast_double_to_i64(recv_box);
    let recv = super::receiver_range::emit_fused_receiver_test(ctx.block(), &obj_bits);
    ctx.block()
        .cond_br(&recv.is_object_pointer, &hit_label, &miss_label);
    ctx.current_block = miss_idx;
    if let Some((p, site)) = witness {
        emit_witness(ctx, recv_box, recv_box, property, p, 0, site);
    }
    emit_complete_read_throw(ctx, &obj_bits, property);
    ctx.current_block = hit_idx;
    if let Some(b) = stable_binding(ctx, object) {
        ctx.wpfacts_tested.push((b, hit_idx));
    }
}

/// The nullish edge of a proven read of `property`: the complete read,
/// which throws the TypeError for `undefined` / `null` (`Cannot read
/// properties of undefined (reading 'm')`, 6.2.5.5 / 7.1.18) and never
/// returns; the block ends in `unreachable`. `obj_bits`: the receiver's
/// bits, nullish on this edge.
pub(crate) fn emit_complete_read_throw(ctx: &mut FnCtx<'_>, obj_bits: &str, property: &str) {
    let feedback_site_id = super::emit_typed_feedback_register_site(
        ctx,
        super::TypedFeedbackKind::PropertyGet,
        property,
        super::TypedFeedbackContract::object_get_by_name(),
    );
    let key_idx = ctx.strings.intern(property);
    let key_handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    let blk = ctx.block();
    let key_box = blk.load(DOUBLE, &key_handle_global);
    let key_bits = blk.bitcast_double_to_i64(&key_box);
    let key_handle = blk.and(I64, &key_bits, POINTER_MASK_I64);
    // A non-object receiver: the complete read throws for nullish.
    let _ = blk.call(
        DOUBLE,
        "js_object_get_field_value",
        &[
            (I64, obj_bits),
            (I64, &key_handle),
            (I64, &feedback_site_id),
        ],
    );
    blk.unreachable();
}

/// `object.property` read through a zero-guard proof.
/// RAYBOX15: a read whose every receiver class lacks the key on the
/// instance and on its whole prototype chain (`ElisionFacts::key_absent`):
/// OrdinaryGet (ECMA-262 10.1.8.1) reaches the chain's end and gives
/// `undefined`. Unguarded proofs only (a guarded receiver may be another
/// object). `Some((nullable, classes))`: whether the nullish test stays, and
/// the receiver classes (check mode tests the claim: `verify_facts::absent`).
fn prove_absent(ctx: &FnCtx<'_>, object: &Expr, property: &str) -> Option<(bool, Vec<u32>)> {
    if property.starts_with('#')
        || crate::expr::element_shape_loop_fact_for_property_get(ctx, object, property).is_some()
    {
        return None;
    }
    let (recv, _) = receiver(ctx, object)?;
    if recv.checked
        || recv.class_ids.is_empty()
        || !recv
            .class_ids
            .iter()
            .all(|&c| ctx.wpfacts.key_absent(c, property))
    {
        return None;
    }
    let nullable = recv.nullable && !tested_in_block(ctx, object);
    Some((nullable, recv.class_ids.to_vec()))
}

/// R-KNOWN-READ: the value the read at `byte_offset` gives whenever its
/// receiver is an object, and whether the nullish test stays.
fn known_read(
    ctx: &FnCtx<'_>,
    object: &Expr,
    property: &str,
    byte_offset: u32,
) -> Option<(Option<i64>, bool)> {
    if byte_offset == 0 || scalar_receiver(ctx, object) {
        return None;
    }
    let site = (byte_offset, property.to_string());
    ctx.wpfacts.known_reads.get(&site).copied()
}

pub(crate) fn try_lower_get(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
    byte_offset: u32,
) -> Result<Option<String>> {
    if let Some((value, nullable)) = known_read(ctx, object, property, byte_offset) {
        crate::expr::note_site("case1-wpfacts-known");
        let recv_box = lower_expr(ctx, object)?;
        if nullable && !tested_in_block(ctx, object) {
            emit_nullish_throw_test(ctx, object, &recv_box, property, byte_offset, None);
        }
        let value = match value {
            Some(n) => {
                crate::verify_facts::known_number(ctx, &recv_box, property, n as f64);
                n as f64
            }
            None => {
                crate::verify_facts::absent_key(ctx, &recv_box, property, &[]);
                f64::from_bits(crate::nanbox::TAG_UNDEFINED)
            }
        };
        return Ok(Some(crate::nanbox::double_literal(value)));
    }
    if let Some((nullable, classes)) = prove_absent(ctx, object, property) {
        crate::expr::note_site("case1-wpfacts-absent");
        let recv_box = lower_expr(ctx, object)?;
        if nullable {
            emit_nullish_throw_test(ctx, object, &recv_box, property, byte_offset, None);
        }
        crate::verify_facts::absent_key(ctx, &recv_box, property, &classes);
        return Ok(Some(crate::nanbox::double_literal(f64::from_bits(
            crate::nanbox::TAG_UNDEFINED,
        ))));
    }
    let Some(p) = prove(ctx, object, property, Access::Get) else {
        return Ok(None);
    };
    if p.guarded() {
        return lower_guarded_get(ctx, object, property, byte_offset, p).map(Some);
    }
    let site = site_id(ctx, property);
    crate::expr::note_site(if p.agrees() {
        "case1-wpfacts"
    } else {
        "case2-wpfacts"
    });
    let recv_box = lower_expr(ctx, object)?;
    if p.nullable {
        // The binding holds an object or null/undefined (F4).
        emit_nullish_throw_test(
            ctx,
            object,
            &recv_box,
            property,
            byte_offset,
            Some((&p, site)),
        );
    }
    let value = {
        let field_ptr = emit_proof_slot_ptr(ctx, &recv_box, &p);
        let val = ctx.block().load(DOUBLE, &field_ptr);
        emit_witness(ctx, &recv_box, &val, property, &p, 0, site);
        // The receiver of a fill push reads the Array while it is being born
        // (wpfacts `push_fills`): its claim holds once the fill is over.
        let filling =
            matches!(object, Expr::This) && ctx.wpfacts.fill_push_recvs.contains(&byte_offset);
        if let Some(r) = p
            .array
            .filter(|_| crate::verify_facts::enabled() && !filling)
        {
            // Check mode: the field's `Arr` claim, on the word just read.
            super::index_get::array_rep::witness_value(
                ctx,
                &val,
                r,
                &format!("field {property} of {}", p.binding),
            );
        }
        if let Some(r) = p.num_rep {
            // Check mode (I32 at rest): the field's Number rep.
            crate::codegen::signature_entry::witness_field_rep(
                ctx,
                r,
                &val,
                &format!("{property} of {}", p.binding),
                p.num_zero_ok,
            );
        }
        // A Number has one encoding in every JS value (the raw double), so
        // a read the facts prove is a Number is the loaded word: no tag
        // test, no select, no branch.
        val
    };
    let numeric = p.number;
    let (semantic, rep) = if numeric {
        (SemanticKind::JsNumber, NativeRep::F64)
    } else {
        (SemanticKind::JsValue, NativeRep::JsValue)
    };
    ctx.record_lowered_value_with_access_mode_and_facts(
        "ClassFieldGet",
        None,
        "class_field_get.wpfacts_t0",
        &LoweredValue {
            semantic,
            rep,
            llvm_ty: DOUBLE,
            value: value.clone(),
        },
        FactsRecord {
            bounds_state: Some(BoundsState::Guarded {
                guard_id: "wpfacts_t0".to_string(),
            }),
            alias_state: None,
            access_mode: Some(BufferAccessMode::CheckedNative),
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: None,
            extra_consumed_facts: Vec::new(),
            extra_rejected_facts: Vec::new(),
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                format!("field={property}"),
                format!("field_index={}", p.slot),
                format!("receiver_proof=wpfacts:{}", p.binding),
            ],
        },
    );
    record(ctx, site, "get", property, &p);
    Ok(Some(value))
}

/// A guarded read (decision 150): the hit arm is the proof's fixed-offset
/// load; every test the proof needs at run time sends a miss to the site's
/// complete generic operation, lowered without the facts, and both arms
/// rejoin.
///
/// The tests, all in the entry block of the site: the receiver is
/// an object (`checked` or `nullable`); its class id is one of the proof's
/// (`checked`; the ids are constants of the compile, nothing is learned).
///
/// A checked site whose key the layout record serves tries the record arm
/// (`layout_read::begin`) first: it hits every receiver whose layout holds
/// the key, class instances, literals and parsed objects alike. The class-id
/// arm runs only on its miss (a class whose key is not at its colour slot),
/// and the ordinary site, on the already evaluated receiver, on the class-id
/// arm's miss.
fn lower_guarded_get(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
    byte_offset: u32,
    p: FieldProof,
) -> Result<String> {
    let site = site_id(ctx, property);
    crate::expr::note_site(if p.checked {
        "case2-wpfacts-checked"
    } else {
        "case1-wpfacts-guarded"
    });
    let recv_box = lower_expr(ctx, object)?;
    let record_arm = if p.checked {
        let bits = ctx.block().bitcast_double_to_i64(&recv_box);
        crate::expr::layout_read::begin(ctx, &bits, property, None)
    } else {
        None
    };
    let hit_idx = ctx.new_block("wpf.gget.hit");
    let miss_idx = ctx.new_cold_block("wpf.gget.miss");
    let done_idx = ctx.new_block("wpf.gget.done");
    let hit_label = ctx.block_label(hit_idx);
    let miss_label = ctx.block_label(miss_idx);
    let done_label = ctx.block_label(done_idx);
    let mut ok: Option<String> = None;
    if p.checked || p.nullable {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(&recv_box);
        let recv = super::receiver_range::emit_fused_receiver_test(blk, &bits);
        let both = match ok.take() {
            Some(prev) => blk.and(crate::types::I1, &prev, &recv.is_object_pointer),
            None => recv.is_object_pointer.clone(),
        };
        if p.checked {
            // The class id is read only on the object edge.
            let chk_idx = ctx.new_block("wpf.gget.cid");
            let chk_label = ctx.block_label(chk_idx);
            ctx.block().cond_br(&both, &chk_label, &miss_label);
            ctx.current_block = chk_idx;
            // A literal family keeps its late keys and names class 0: its
            // objects carry the family descriptor's layout word, not a class
            // id (every other class is told by its class id alone).
            let literals: Vec<u32> = p
                .class_ids
                .iter()
                .copied()
                .filter(|c| ctx.program_layouts.literal_families.contains(c))
                .collect();
            let literal_families: Vec<String> = literals
                .into_iter()
                .filter_map(|c| crate::lower_call::direct_method_guard::family_layout_id(ctx, c))
                .collect();
            let blk = ctx.block();
            // Word 0 is an object's class id but also an array's or a
            // string's `length`: `[x]` would pass for a class whose id is 1.
            // Only a GC_TYPE_OBJECT carries a class id there.
            let type_ptr = super::receiver_range::emit_field_ptr(
                blk,
                &recv.biased,
                -(perry_abi::GC_HEADER_SIZE as i64),
            );
            let type_byte = blk.load(I8, &type_ptr);
            let is_object = crate::target_layout::emit_gc_type_is_object(blk, I8, &type_byte);
            let hdr = super::receiver_range::emit_field_ptr(blk, &recv.biased, 0);
            let cid = blk.load(I32, &hdr);
            let mut any: Option<String> = None;
            for c in &p.class_ids {
                let eq = blk.icmp_eq(I32, &cid, &c.to_string());
                any = Some(match any {
                    Some(prev) => blk.or(crate::types::I1, &prev, &eq),
                    None => eq,
                });
            }
            if !literal_families.is_empty() {
                let word_ptr = super::receiver_range::emit_field_ptr(blk, &recv.biased, 4);
                let word = blk.load(I32, &word_ptr);
                for id in &literal_families {
                    let eq = blk.icmp_eq(I32, &word, id);
                    // 0: the runtime could not register the layout.
                    let registered = blk.icmp_ne(I32, id, "0");
                    let eq = blk.and(crate::types::I1, &eq, &registered);
                    any = Some(match any {
                        Some(prev) => blk.or(crate::types::I1, &prev, &eq),
                        None => eq,
                    });
                }
            }
            ok = any.map(|any| blk.and(crate::types::I1, &is_object, &any));
        } else {
            ok = Some(both);
        }
    }
    match ok {
        Some(c) => ctx.block().cond_br(&c, &hit_label, &miss_label),
        None => ctx.block().br(&hit_label),
    }
    ctx.current_block = hit_idx;
    let fast = {
        let field_ptr = emit_proof_slot_ptr(ctx, &recv_box, &p);
        let val = ctx.block().load(DOUBLE, &field_ptr);
        emit_witness(ctx, &recv_box, &val, property, &p, 0, site);
        val
    };
    if p.maybe_absent {
        // A declared key holds the hole until stored: an absent key reads
        // through the prototype chain, which is the generic operation.
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(&fast);
        let hole = blk.icmp_eq(
            I64,
            &bits,
            &crate::nanbox::i64_literal(crate::nanbox::TAG_HOLE),
        );
        blk.cond_br(&hole, &miss_label, &done_label);
    } else {
        ctx.block().br(&done_label);
    }
    let fast_end = ctx.block().label.clone();
    ctx.current_block = miss_idx;
    let slow = if record_arm.is_some() {
        // The record arm has missed: the ordinary site, without a second
        // record arm and without lowering the receiver again.
        crate::expr::calls::emit_call_location_at(ctx, byte_offset);
        super::property_get::generic_dispatch::lower_property_site_tail(
            ctx,
            property,
            None,
            recv_box.clone(),
        )?
    } else {
        let generic = Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(object.clone()),
            property: property.to_string(),
            byte_offset,
        };
        let was_off = std::mem::replace(&mut ctx.wpfacts_off, true);
        let slow = lower_expr(ctx, &generic);
        ctx.wpfacts_off = was_off;
        slow?
    };
    let slow_end = ctx.block().label.clone();
    ctx.block().br(&done_label);
    ctx.current_block = done_idx;
    let value = ctx
        .block()
        .phi(DOUBLE, &[(&fast, &fast_end), (&slow, &slow_end)]);
    record(ctx, site, "get", property, &p);
    Ok(match record_arm {
        Some(arm) => crate::expr::layout_read::finish(ctx, arm, &value),
        None => value,
    })
}

/// The proof of an elided store, with its site id (the store emission lives
/// in `property_set.rs`, shared with the `Ptr<Shape>` route).
pub(crate) struct StoreProof {
    pub proof: FieldProof,
    pub site: u64,
}

pub(crate) fn prove_store(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
    access: Access,
) -> Option<StoreProof> {
    let proof = prove(ctx, object, property, access)?;
    // A non-writable defined key's `[[Set]]` fails; no proof stores its slot.
    if proof
        .class_names
        .iter()
        .any(|class| super::property_set::class_key_attributed(ctx, class, property))
    {
        return None;
    }
    let site = site_id(ctx, property);
    record(
        ctx,
        site,
        if access == Access::Update {
            "update"
        } else {
            "set"
        },
        property,
        &proof,
    );
    Some(StoreProof { proof, site })
}

/// F6 at an element access `o.f[i]`: the element kind of the typed array
/// `o.f` reads, when `o.f` is an elided read of a field that holds only
/// stable typed-array owners of one kind and nothing else (no
/// null/undefined). The element access may then skip its receiver test and
/// owner-brand test; the bounds test stays (a detached owner has length 0).
pub(crate) fn ta_field_kind(ctx: &FnCtx<'_>, ta_expr: &Expr) -> Option<u8> {
    let Expr::PropertyGet {
        object, property, ..
    } = ta_expr
    else {
        return None;
    };
    let p = prove(ctx, object, property, Access::Get)?;
    (p.ta_stable && !p.nullable && p.kind_mask == K_OBJ)
        .then_some(p.ta_kind)
        .flatten()
}

impl FieldProof {
    /// The header form predicted for the objects this record describes (`HeaderForm`:
    /// every ordinary object has the meta word today). Sites take their slot base
    /// from here, never from the type byte.
    pub(crate) fn form(&self) -> crate::target_layout::HeaderForm {
        crate::target_layout::HeaderForm::Meta
    }
}

#[cfg(test)]
#[path = "wpfacts_access_tests.rs"]
mod tests;

/// ACCBUILD2 P3: the accessor function a named site at `offset` calls, when
/// the facts prove it (`ElisionFacts::accessors`, the site of `kind`): the
/// receiver's chain ends at one accessor property of the holder class's
/// prototype with exactly one setter (`AccessorKind::Set`) or getter, so [[Set]] / [[Get]]
/// call it with the receiver as `this` (10.1.9.2 step 3, 10.1.8.1). The call
/// is direct, with no fallback beside it. The flag is `nullable` (COVER3):
/// the receiver can also be `undefined` / `null`, and the caller keeps the
/// one receiver test whose nullish edge is the complete operation (it
/// throws). `None`: the site keeps its ordinary lowering.
pub(crate) fn proven_accessor_fn(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
    offset: u32,
    kind: crate::codegen::AccessorKind,
) -> Option<(String, bool)> {
    let set = kind == crate::codegen::AccessorKind::Set;
    // A scalar-replaced receiver is no object (`scalar_receiver`): its
    // accesses are the frame slots' own, never a call with a `this`.
    if ctx.wpfacts_off
        || property.starts_with('#')
        || ctx.is_static_class_this(object)
        || scalar_receiver(ctx, object)
    {
        return None;
    }
    let (cid, symbol, nullable) = ctx
        .wpfacts
        .accessors
        .get(&(offset, property.to_string(), kind))?
        .clone();
    let prefix = if set { "__set_" } else { "__get_" };
    let member = format!("{prefix}{property}");
    // The symbol is the holder module's own (`program_facts.rs`
    // `accessor_symbol_in`). The holder's names in this module, if any (the
    // local class of `cid`, or the imported class stub(s) the source module's
    // id is registered under: `class_ids`, an alias and its canonical name),
    // must all give that same symbol; a disagreement keeps the site generic.
    let mut names: Vec<String> = class_name_of(ctx, cid).into_iter().collect();
    names.extend(
        ctx.class_ids
            .iter()
            .filter(|&(name, &id)| id == cid && ctx.classes.contains_key(name))
            .map(|(name, _)| name.clone()),
    );
    let mut found: Option<String> = None;
    for class in names {
        if super::property_get::class_has_evaluated_accessor(ctx, &class)
            || ctx
                .classes
                .get(&class)
                .is_some_and(|c| c.static_accessor_names.iter().any(|n| n == property))
        {
            return None;
        }
        let f = ctx.methods.get(&(class, member.clone()))?;
        if *f != symbol {
            return None;
        }
        found = Some(f.clone());
    }
    if found.is_none() {
        // No name for the holder here (it is reached through a re-export or
        // a value, never named): declare the holder module's accessor with
        // the signature its module defines it with (`method_registry.rs`
        // imported getters / setters: `double (double this)` and
        // `double (double this, double value)`).
        let params = if set {
            vec![DOUBLE, DOUBLE]
        } else {
            vec![DOUBLE]
        };
        ctx.pending_declares.push((symbol.clone(), DOUBLE, params));
    }
    Some((symbol, nullable))
}

/// ONCHANGE2: the method body a named call `object.property( ... )` at
/// `offset` runs, when the facts prove it (`ElisionFacts::method_calls`):
/// every receiver is an object (the member read cannot throw, 13.3.6.2) and
/// the key's value at every receiver is the one method body `F` of the
/// holder class (an ordinary method: not a generator, not async, not an
/// accessor). 7.3.14 Call then runs `F` with the receiver as `this`; the
/// call is direct, with no guard and no fallback beside it. Returns the
/// holder class (the class that declares `F`) and `F`'s public entry, the
/// one the dispatch tower's case arm calls. `None`: the site keeps its
/// ordinary lowering.
///
/// ONCHANGE3: the entry is the facts' symbol, named from the holder's own
/// module (`program_facts.rs` `method_symbol_in`). The holder's names here,
/// if any, must give that same entry (else generic: the records disagree);
/// with no name here (the class is reached through a value or a
/// re-export), the entry is declared with the signature its module defines
/// it with (`double (double this, double x params)`, as method_registry.rs
/// declares an imported class's methods) and called with the facts' ABI.
pub(crate) fn proven_method_fn(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
    offset: u32,
) -> Option<(Option<String>, String, crate::DirectAbi, bool)> {
    if ctx.wpfacts_off
        || !perry_hir::method_call::named_site(property, offset)
        || ctx.is_static_class_this(object)
        // A scalar-replaced receiver is no object: the escape pass kept it in
        // frame slots only because `simple_scalar_method_summary` inlines this
        // call over those slots (`scalar_method.rs`); a direct entry would pass
        // the never-written binding slot as `this`.
        || scalar_receiver(ctx, object)
    {
        return None;
    }
    let (cid, fid, symbol, abi, nullable, imported_instance) = ctx
        .wpfacts
        .method_calls
        .get(&(offset, property.to_string()))?
        .clone();
    if imported_instance {
        debug_assert!(!nullable && matches!(object, Expr::LocalGet(_)));
        ctx.pending_declares.push((
            symbol.clone(),
            DOUBLE,
            vec![DOUBLE; abi.params as usize + 1],
        ));
        return Some((None, symbol, abi, false));
    }
    // NULLCALL1: a receiver a dominating access of the same binding has
    // tested already is an object here.
    let nullable = nullable && !tested_in_block(ctx, object);
    // The holder's names in this module (as `proven_accessor_fn`): each must
    // declare `F` itself under `property` and give the same entry.
    let mut names: Vec<String> = class_name_of(ctx, cid).into_iter().collect();
    names.extend(
        ctx.class_ids
            .iter()
            .filter(|&(name, &id)| id == cid && ctx.classes.contains_key(name))
            .map(|(name, _)| name.clone()),
    );
    let mut found: Option<(String, String)> = None;
    let mut stub_named = false;
    for class in names {
        let c = ctx.classes.get(&class)?;
        let method = c.methods.iter().rev().find(|m| m.name == property)?;
        // ONCHANGE4: a class imported here is a structural stub
        // (`codegen/mod.rs` imported_class_stubs: every method id 0, no
        // params, no body). Its entry is the holder module's own name
        // (method_registry.rs Phase F: `symbol_names::method(source prefix,
        // class, m)`, declared `double(double this, double x params)`), and
        // the facts' symbol was checked against that module's body
        // (`method_symbol_in`: the last method `m` is `F`, ordinary). The
        // name must give the facts' symbol; the call takes the facts' ABI.
        // A local class never passes as a stub: its body `F` has the id the
        // facts name, else `method_symbol_in` named no symbol.
        let stub = method.id == 0 && method.params.is_empty() && method.body.is_empty() && fid != 0;
        if stub {
            if *ctx.methods.get(&(class.clone(), property.to_string()))? != symbol {
                return None;
            }
            stub_named = true;
            continue;
        }
        if perry_hir::method_call::target_in_class(c, fid, property).is_none()
            || super::property_get::class_has_evaluated_accessor(ctx, &class)
        {
            return None;
        }
        let f = ctx.methods.get(&(class.clone(), property.to_string()))?;
        if f.starts_with("perry_static_") || *f != symbol {
            return None;
        }
        if found.is_none() {
            found = Some((class, f.clone()));
        }
    }
    match found {
        Some((class, f)) => Some((Some(class), f, abi, nullable)),
        // Named here only by an imported stub: the entry is declared already.
        None if stub_named => Some((None, symbol, abi, nullable)),
        None => {
            let params = vec![DOUBLE; abi.params as usize + 1];
            ctx.pending_declares.push((symbol.clone(), DOUBLE, params));
            Some((None, symbol, abi, nullable))
        }
    }
}

/// ACCBUILD2 P3: a named read the facts prove calls one getter: the getter's
/// direct call with the receiver as `this`; its result is the read's value.
/// COVER3: a receiver that can be `undefined` / `null` keeps the one
/// receiver test; its nullish edge is the complete [[Get]], whose ToObject
/// throws the TypeError (6.2.5.5, 7.1.18) before any getter runs.
/// `read` is the PropertyGet itself: the compound's GetValue
/// (`FnCtx::compound_get`) is the `UpdateGet` site, any other read the `Get`.
pub(crate) fn try_lower_proven_getter(
    ctx: &mut FnCtx<'_>,
    read: &Expr,
    object: &Expr,
    property: &str,
    offset: u32,
) -> Result<Option<String>> {
    let kind = if ctx.compound_get.is_some_and(|g| std::ptr::eq(g, read)) {
        crate::codegen::AccessorKind::UpdateGet
    } else {
        crate::codegen::AccessorKind::Get
    };
    let Some((fn_name, nullable)) = proven_accessor_fn(ctx, object, property, offset, kind) else {
        return Ok(None);
    };
    let recv = lower_expr(ctx, object)?;
    if nullable && !tested_in_block(ctx, object) {
        emit_nullish_throw_test(ctx, object, &recv, property, offset, None);
    }
    if crate::verify_facts::enabled() {
        witness_proven_accessor(ctx, &recv, property, &fn_name, false);
    }
    Ok(Some(ctx.block().call(DOUBLE, &fn_name, &[(DOUBLE, &recv)])))
}

/// VFSUITE1: a facts-verification build checks what a proven accessor call
/// relies on, at the call, after the receiver (and its nullish test) and
/// before the getter runs (a setter: after the value, before the setter):
/// the receiver `recv` is an object, has no own `property`, and its
/// prototype chain gives an accessor whose getter (`setter`: setter) is
/// exactly the body `fn_name`. A miss is a false proof
/// (`perry_verify_facts_accessor`).
pub(crate) fn witness_proven_accessor(
    ctx: &mut FnCtx<'_>,
    recv: &str,
    property: &str,
    fn_name: &str,
    setter: bool,
) {
    crate::verify_facts::covered(
        crate::verify_facts::Fact::AccessorCall,
        || serde_json::json!({ "key": property, "callee": fn_name, "setter": setter }),
    );
    let idx = ctx.strings.intern(property);
    let key_handle = format!("@{}", ctx.strings.entry(idx).handle_global);
    let key = ctx.block().load(DOUBLE, &key_handle);
    let entry = format!("ptrtoint (ptr @{fn_name} to i64)");
    let half = if setter { "setter" } else { "getter" };
    let what =
        format!("the receiver of .{property} is an object whose {property} {half} is {fn_name}");
    let site =
        crate::verify_facts::site_arg(ctx, &what, crate::verify_facts::Fact::AccessorCall, &[]);
    let len = site.len.clone().expect("verification site metadata");
    ctx.block().call(
        I32,
        "perry_verify_facts_accessor",
        &[
            (DOUBLE, recv),
            (DOUBLE, &key),
            (I64, &entry),
            (I32, if setter { "1" } else { "0" }),
            (I64, &site.pointer),
            (I64, &len),
        ],
    );
}

/// A named read proven to call a `URL.prototype` attribute getter
/// (`ElisionFacts::url_getter_reads`: every receiver a URL, the getter
/// unwritten, no own key): the getter's body on the receiver,
/// `js_url_get_<key in snake case>` (the runtime's one export per attribute,
/// which reads the URL's fixed slots). A compound's GetValue keeps its
/// generic read.
pub(crate) fn try_lower_url_getter(
    ctx: &mut FnCtx<'_>,
    read: &Expr,
    object: &Expr,
    property: &str,
    offset: u32,
) -> Result<Option<String>> {
    if ctx.wpfacts_off
        || ctx.compound_get.is_some_and(|g| std::ptr::eq(g, read))
        || !ctx
            .wpfacts
            .url_getter_reads
            .contains(&(offset, property.to_string()))
    {
        return Ok(None);
    }
    let mut body = String::from("js_url_get_");
    for c in property.chars() {
        if c.is_ascii_uppercase() {
            body.push('_');
            body.push(c.to_ascii_lowercase());
        } else {
            body.push(c);
        }
    }
    super::url_helpers::lower_url_string_getter(ctx, object, &body).map(Some)
}
