//! Which heritage a `super()` sees when one class TEMPLATE is evaluated more
//! than once (#9364).
//!
//! `CLASS_DYNAMIC_PARENT_VALUE` is keyed by TEMPLATE class id and is last-wins,
//! so a factory that evaluates its class twice leaves exactly one parent
//! recorded — the last one. That is the value the compiled constructor's
//! `super()` leg reads back (`js_get_dynamic_parent_value`). When the recorded
//! parent is an EARLIER evaluation of the same template, replaying that
//! parent's constructor re-reads the same entry, resolves the same parent, and
//! re-enters the same constructor: unbounded recursion into the stack guard
//! page.
//!
//! ```text
//! function mk(P) { class D extends (P ?? Object) { constructor(d) { super(d); … } } return D; }
//! const A = mk(null);   // stash[D] = Object
//! const B = mk(A);      // stash[D] = A   <- last-wins
//! new B({});            // B.super -> A, A.super -> stash[D] -> A -> …
//! ```
//!
//! Every evaluation already carries its OWN heritage as an own property on its
//! class object (`js_class_evaluation_object`), and the two consumers that were
//! already per-evaluation — the prototype chain
//! (`class_evaluation_prototype_value`) and the capture snapshot
//! (`pinned_class_object_for_ancestor`) — read it from there. The `super()` leg
//! could not, because a compiled constructor knows only its template class id.
//! This module supplies the missing context: the class OBJECT whose constructor
//! is currently being replayed, so a `super()` inside that replay resolves THAT
//! evaluation's parent instead of the template's.

use super::*;

/// NaN-boxed class OBJECTS whose constructors are being replayed on this
/// thread, innermost last. Pushed around the constructor call and popped by
/// [`ActiveClassEvaluation`]'s `Drop`; a JS throw runs no `Drop`, so the
/// landing pad pops the frames it abandoned
/// ([`crate::exception::marks::CatchStacks`]).
///
/// These are live heap pointers held across a user constructor body, so the
/// class side-table root scanner visits and forwards them
/// (`gc_roots::scan_class_side_table_roots_mut`).
static ACTIVE_CLASS_EVALUATIONS: crate::exception::marks::CatchStackKey<u64> =
    crate::exception::marks::CatchStackKey::new(|stacks| &stacks.active_class_evaluation);

/// Pops the frame [`push_active_class_evaluation`] pushed.
pub(crate) struct ActiveClassEvaluation(());

impl Drop for ActiveClassEvaluation {
    fn drop(&mut self) {
        ACTIVE_CLASS_EVALUATIONS.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

/// Record `class_value` as the evaluation whose constructor is about to run.
///
/// A value that is not a per-evaluation class object (a class DECLARATION, or
/// a template's first evaluation, replayed by class id) pushes an empty frame:
/// it has no evaluation to distinguish, and an outer evaluation of the same
/// template must not answer for its constructor.
///
/// Inlined, so that the frame mark is the one of the constructing function.
#[inline(always)]
pub(crate) fn push_active_class_evaluation(class_value: f64) -> ActiveClassEvaluation {
    push_active_class_evaluation_at(crate::exception::marks::frame_mark(), class_value);
    ActiveClassEvaluation(())
}

/// Does the innermost frame name an evaluation (and not an empty frame)?
#[inline]
pub(crate) fn class_evaluation_is_active() -> bool {
    ACTIVE_CLASS_EVALUATIONS.with(|stack| {
        let top = stack.borrow().last().copied();
        top.is_some_and(|bits| bits != crate::value::TAG_UNDEFINED)
    })
}

pub(crate) fn push_active_class_evaluation_at(mark: usize, class_value: f64) {
    let bits = if is_class_object_value(class_value) {
        class_value.to_bits()
    } else {
        crate::value::TAG_UNDEFINED
    };
    ACTIVE_CLASS_EVALUATIONS.with(|stack| stack.borrow_mut().push(mark, bits));
}

pub(crate) fn active_class_evaluations_unwind_to(sp: usize) {
    ACTIVE_CLASS_EVALUATIONS.with(|stack| {
        stack.borrow_mut().unwind_to(sp);
    });
}

#[cfg(any(test, target_os = "wasi"))]
pub(crate) fn active_class_evaluations_restore_depth(depth: usize) {
    ACTIVE_CLASS_EVALUATIONS.with(|stack| stack.borrow_mut().restore_depth(depth));
}

pub(crate) fn active_class_evaluations_check_marks(sp: usize) {
    ACTIVE_CLASS_EVALUATIONS.with(|stack| {
        crate::exception::marks::check_marks(stack.borrow().marks(), sp, "active_class_evaluation")
    });
}

#[cfg(test)]
pub(crate) fn active_class_evaluations_depth() -> usize {
    ACTIVE_CLASS_EVALUATIONS.with(|stack| stack.borrow().len())
}

/// This evaluation's pinned heritage, when `class_id` is the template of the
/// class object whose constructor is currently being replayed.
///
/// Only the innermost frame is consulted: a `super()` leg belongs to the
/// constructor that is running, and each nested replay pushes its own frame, so
/// a chain of same-template evaluations walks one step per level instead of
/// resolving to the same parent forever. `None` means "no per-evaluation answer
/// here" — the caller falls back to the template stash.
pub(crate) fn active_class_evaluation_parent(class_id: u32) -> Option<f64> {
    if class_id == 0 {
        return None;
    }
    let bits = ACTIVE_CLASS_EVALUATIONS.with(|stack| stack.borrow().last().copied())?;
    let class_value = f64::from_bits(bits);
    if !is_class_object_value(class_value) {
        return None;
    }
    let obj = crate::value::JSValue::from_bits(bits).as_pointer::<ObjectHeader>();
    if obj.is_null() || crate::object::object_member_class_id(obj) != class_id {
        return None;
    }
    class_object_pinned_parent(obj)
}

/// The lexical constructor currently being replayed, rather than its heritage.
pub(crate) fn active_class_evaluation_value(class_id: u32) -> Option<f64> {
    let bits = ACTIVE_CLASS_EVALUATIONS.with(|stack| stack.borrow().last().copied())?;
    let value = f64::from_bits(bits);
    if !is_class_object_value(value) {
        return None;
    }
    let obj = crate::value::JSValue::from_bits(bits).as_pointer::<ObjectHeader>();
    (!obj.is_null() && crate::object::object_member_class_id(obj) == class_id).then_some(value)
}

/// Visit + forward the class objects held by the active replay frames.
pub(crate) fn scan_active_class_evaluations_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    ACTIVE_CLASS_EVALUATIONS.with(|stack| {
        for value_bits in stack.borrow_mut().iter_mut() {
            visitor.visit_nanbox_u64_slot(value_bits);
        }
    });
}

/// Does `parent_bits` denote the very class being defined?
///
/// A class is never its own superclass, so such a heritage value is not a
/// usable parent edge — the same rejection `js_register_class_parent_dynamic`
/// already applies to its `register_class` calls (`parent_cid != class_id`).
/// The VALUE stash needs it too, and for the same reason.
///
/// It is the shared-template hazard above in its other half. A function-body
/// class DECLARATION with no captures, no private elements and no computed keys
/// keeps the shared-template lowering and has no per-evaluation class object at
/// all, so both evaluations answer to one class id and `mk(null) === mk(A)`:
///
/// ```text
/// function mk(P) { class D extends (P ?? Object) {} return D; }
/// const A = mk(null);   // stash[D] = Object
/// const B = mk(A);      // A *is* `ClassRef(D)` — a self-edge
/// new B();
/// ```
///
/// Without this guard the second evaluation records `ClassRef(D)` against D, and
/// every `super()` in D's constructor resolves its parent to D and re-enters D's
/// constructor. There is no class object to distinguish the evaluations, so the
/// active-replay override above cannot help here; rejecting the write keeps
/// whichever heritage the earlier evaluation recorded, which is the only
/// heritage this single class id can describe.
///
/// Deliberately limited to the ClassRef (INT32) form: a POINTER-tagged
/// per-evaluation class OBJECT that shares the template id is a *different*
/// class value with its own pinned heritage, and rejecting those would break the
/// factory chains that lowering already models correctly.
pub(crate) fn is_self_heritage_value(class_id: u32, parent_bits: u64) -> bool {
    crate::object::class_value::class_value_id_bits(parent_bits) == Some(class_id)
}

/// #10624: monotone "has any class object ever pinned its own heritage"
/// flag. `js_class_evaluation_object` arms it before its own write, so
/// anything it can EVER make true (an instance pinned to its constructing
/// class object, or a class_id that has more than one live per-evaluation
/// parent) is only reachable once this is armed. `instanceof`'s value-aware
/// chain walk (`object/instanceof.rs`'s `class_chain_reaches_dynamic`) is
/// gated on it: the overwhelming majority of programs never evaluate a
/// heritage-carrying class expression more than once, and this keeps that
/// case at one relaxed atomic load instead of a table lookup at every hop of every
/// `instanceof` check. See `registry_latch.rs`.
pub(crate) static CLASS_OBJECT_HERITAGE_PIN_LATCH: crate::registry_latch::RegistryLatch =
    crate::registry_latch::RegistryLatch::new();

/// Record on `inst` which SPECIFIC class evaluation is constructing it
/// (#10624), when `classobj_value` is a per-evaluation class object with a
/// heritage of its own. A no-op for an ordinary class DECLARATION value and
/// for a heritage-less class object: the plain class_id registry is already
/// exact for those.
///
/// `js_class_evaluation_object`'s pin lives on the CLASS OBJECT and answers
/// "what is MY parent". An INSTANCE carries only its class's shared TEMPLATE
/// `class_id`, identical for every evaluation of the same factory, and the
/// `CLASS_REGISTRY`/`get_parent_class_id` table is last-write-wins, so a
/// member lookup on an instance of an EARLIER evaluation must start from the
/// class object that built it.
///
/// That record is internal state, never a property. OrdinaryObjectCreate
/// (ECMA-262 10.1.12) and OrdinaryCreateFromConstructor (10.1.13) give the
/// new object its internal slots and no own properties, and
/// ClassDefinitionEvaluation (15.7.14) lets an instance name its evaluation
/// only through [[Prototype]] and internal state. The record is the
/// instance's evaluation brand (`shapes::object_evaluation_brand`): the most
/// derived class object that constructed it, which every construct path
/// stamps. An own key here would take the instance's first slot and move
/// every key the constructor stores by one.
pub(crate) fn pin_instance_constructing_class(inst: *mut ObjectHeader, classobj_value: f64) {
    if inst.is_null() || !is_class_object_value(classobj_value) {
        return;
    }
    let class_ptr = crate::value::js_nanbox_get_pointer(classobj_value) as *const ObjectHeader;
    if class_ptr.is_null() || class_object_pinned_parent(class_ptr).is_none() {
        return;
    }
    // A derived constructor may replay several fresh ancestors. Keep the
    // first (most derived) class object: later super() legs would otherwise
    // replace it with a deeper ancestor and lose the nearer prototype chain.
    if instance_pinned_constructing_class(inst).is_some() {
        return;
    }
    // `js_class_evaluation_object` already armed `CLASS_OBJECT_HERITAGE_PIN_LATCH`
    // before writing `class_ptr`'s own pin above (the ordering rule in
    // `registry_latch.rs`) — that write happens-before this one in this
    // thread's program order, so the latch is already armed here.
    unsafe {
        if crate::object::layout_desc::is_family_object(inst) {
            let scope = crate::gc::RuntimeHandleScope::new();
            let object = scope.root_raw_mut_ptr(inst);
            let value = scope.root_nanbox_f64(classobj_value);
            let (meta, _) =
                // A1_UNPROVEN: tested by the layout word (is_family_object), not the type byte (kind-A/B question for S0b-S0e).
                object.across_mut::<ObjectHeader, _>(|| crate::object::object_meta_ensure(crate::meta_obj_runtime_born!(inst), crate::object::MetaReason::EvalBrand));
            crate::gc::satb_pre_store(
                std::ptr::addr_of!((*meta).private_evaluation_brand) as *const u64
            );
            (*meta).private_evaluation_brand = value.get_nanbox_f64().to_bits();
            crate::gc::runtime_write_barrier_slot(
                meta as usize,
                std::ptr::addr_of!((*meta).private_evaluation_brand) as usize,
                (*meta).private_evaluation_brand,
            );
            return;
        }
        // Any other receiver: a brand it already carries is a more derived
        // evaluation's and stays; one with none (the instance a statically
        // declared subclass allocated) takes this evaluation's.
        if crate::object::object_is_shaped(inst)
            && crate::object::shapes::object_evaluation_brand(inst) == 0
        {
            crate::object::shapes::stamp_evaluation_holder(inst, classobj_value.to_bits());
        }
    }
}

/// The class object [`pin_instance_constructing_class`] recorded for `obj`,
/// or `None` when `obj` was built by no class evaluation with a heritage —
/// including the common case where the latch alone already answers "no"
/// without looking at `obj` at all.
pub(crate) fn instance_pinned_constructing_class(obj: *const ObjectHeader) -> Option<f64> {
    if CLASS_OBJECT_HERITAGE_PIN_LATCH.is_idle() {
        return None;
    }
    // A family object answers with its evaluation brand: the class object
    // that constructed it. On its family's own layout word that is the
    // metadata brand; on a class evaluation's copy of the layout it is the
    // copy's shape brand, which names the evaluation it was born from, the
    // most derived constructing class object (`object_evaluation_brand`).
    unsafe {
        if !obj.is_null() && crate::object::layout_desc::is_family_object(obj) {
            let brand = crate::object::shapes::object_evaluation_brand(obj);
            return (brand != 0).then(|| f64::from_bits(brand));
        }
        // Any other instance: its shape's evaluation brand, when that class
        // object has a heritage. A heritage-less evaluation brands its
        // instances too and records nothing here.
        if !crate::object::object_is_shaped(obj) {
            return None;
        }
        let brand = f64::from_bits(crate::object::shapes::object_evaluation_brand(obj));
        if !is_class_object_value(brand) {
            return None;
        }
        let class = crate::value::js_nanbox_get_pointer(brand) as *const ObjectHeader;
        class_object_pinned_parent(class).map(|_| brand)
    }
}

#[cfg(test)]
#[path = "evaluation_heritage/tests.rs"]
mod tests;
