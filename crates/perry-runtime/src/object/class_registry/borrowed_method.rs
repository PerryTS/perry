//! The captured variables of a method that runs on a receiver of another
//! class evaluation.
//!
//! A class declaration that a function evaluates again and again copies its
//! captured variables into hidden fields of each instance, and its methods read
//! them there. That holds while the receiver is an instance of the evaluation
//! the method belongs to. `A.prototype.m.call(b)`, `super.m()` after a relink
//! and an extracted `#m` run on another receiver, so the call names the
//! method's own evaluation here and the first reads of the body take the
//! captures from that evaluation.

use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

/// Calls that named an evaluation the body has not read yet, in all threads.
///
/// **This symbol is ABI.** Generated code loads it before it reads a capture
/// field.
#[unsafe(no_mangle)]
pub static PERRY_BORROWED_METHOD_ARMED: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy)]
struct Borrowed {
    class_id: u32,
    captures: u32,
    receiver: u64,
    /// The evaluation's class object, or the class value of the first one.
    evaluation: u64,
}

crate::perry_thread_local! {
    static BORROWED: std::cell::Cell<Option<Borrowed>> = const { std::cell::Cell::new(None) };
}

fn replace(next: Option<Borrowed>) {
    let armed = u32::from(next.is_some());
    let was = u32::from(BORROWED.with(|cell| cell.replace(next)).is_some());
    if armed != was {
        PERRY_BORROWED_METHOD_ARMED.fetch_add(armed.wrapping_sub(was), Ordering::Relaxed);
    }
}

/// The method of `class_id` with body `code`, of the evaluation `evaluation`
/// (`None`: the first one), is about to run on `this`. Nothing may run between
/// this and the body.
pub(crate) fn enter_borrowed_method(
    class_id: u32,
    code: usize,
    evaluation: Option<f64>,
    this: f64,
) {
    if evaluation.is_some_and(|own| crate::object::field_get_set::is_built_by_evaluation(this, own))
    {
        return;
    }
    let reads = declarations::class_declaration(class_id).is_some_and(|decl| {
        decl.flags & declarations::CLASS_DECL_INSTANCE_CAPTURES != 0
            && decl.members().iter().any(|m| {
                m.code as usize == code && m.flags & declarations::CLASS_MEMBER_READS_CAPTURES != 0
            })
    });
    if reads {
        arm_borrowed_method(class_id, evaluation, this);
    }
}

/// [`enter_borrowed_method`] for a body that is known to read its captures.
#[inline(never)]
pub(crate) fn arm_borrowed_method(class_id: u32, evaluation: Option<f64>, this: f64) {
    let evaluation =
        evaluation.unwrap_or_else(|| crate::object::class_constructor_ref_value(class_id));
    let receiver = crate::object::field_get_set::class_evaluation_of(this, class_id);
    let captures = if is_class_object_value(evaluation) {
        if receiver.is_some_and(|own| own.to_bits() == evaluation.to_bits()) {
            return;
        }
        crate::object::class_constructors::class_object_capture_count(evaluation)
    } else {
        if receiver.is_none() && is_instance_of_first_evaluation(this, class_id) {
            return;
        }
        crate::object::class_constructors::class_capture_count(class_id)
    };
    replace((captures > 0).then_some(Borrowed {
        class_id,
        captures,
        receiver: this.to_bits(),
        evaluation: evaluation.to_bits(),
    }));
}

/// Whether `this` is an instance of `class_id` that, without a recorded
/// evaluation of its own, belongs to the first one.
pub(crate) fn is_instance_of_first_evaluation(this: f64, class_id: u32) -> bool {
    let value = crate::value::JSValue::from_bits(this.to_bits());
    if !value.is_pointer() {
        return false;
    }
    let object = value.as_pointer::<ObjectHeader>();
    if object.is_null() || unsafe { !crate::object::object_is_shaped(object) } {
        return false;
    }
    let mut own = crate::object::object_member_class_id(object);
    for _ in 0..32 {
        if own == class_id {
            return true;
        }
        match get_parent_class_id(own) {
            Some(parent) if parent != 0 && parent != own => own = parent,
            _ => return false,
        }
    }
    false
}

/// [`is_instance_of_first_evaluation`], also for an object of no class of its
/// own that inherits from that evaluation's prototype: a base constructor
/// returned it.
pub(crate) fn inherits_first_evaluation(this: f64, class_id: u32) -> bool {
    if is_instance_of_first_evaluation(this, class_id) {
        return true;
    }
    let first = crate::object::class_value::class_decl_prototype_link(class_id);
    if first.is_null() {
        return false;
    }
    let mut value = crate::value::JSValue::from_bits(this.to_bits());
    for _ in 0..32 {
        if !value.is_pointer() {
            return false;
        }
        let object = value.as_pointer::<ObjectHeader>();
        if object.is_null() || unsafe { !crate::object::object_is_shaped(object) } {
            return false;
        }
        if object == first.cast_const() {
            return true;
        }
        value = crate::value::JSValue::from_bits(unsafe {
            crate::object::shapes::object_prototype_word(object)
        });
    }
    false
}

/// Codegen FFI: does the running call of a method of `class_id` on `this` read
/// its captures from the evaluation it named?
#[unsafe(no_mangle)]
pub extern "C" fn js_borrowed_method_reads(class_id: u32, this: f64) -> i32 {
    let borrowed = BORROWED.with(|cell| cell.get());
    i32::from(borrowed.is_some_and(|b| b.class_id == class_id && b.receiver == this.to_bits()))
}

/// Codegen FFI: capture `index` of the evaluation the running call named. The
/// last one ends the reads.
#[unsafe(no_mangle)]
pub extern "C" fn js_borrowed_method_capture(class_id: u32, index: u32) -> f64 {
    let Some(borrowed) = BORROWED.with(|cell| cell.get()) else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    if index + 1 >= borrowed.captures {
        replace(None);
    }
    crate::object::class_constructors::evaluation_capture_value(
        f64::from_bits(borrowed.evaluation),
        class_id,
        index,
    )
}

pub(crate) fn scan_borrowed_method_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    BORROWED.with(|cell| {
        if let Some(mut borrowed) = cell.get() {
            visitor.visit_nanbox_u64_slot(&mut borrowed.receiver);
            visitor.visit_nanbox_u64_slot(&mut borrowed.evaluation);
            cell.set(Some(borrowed));
        }
    });
}

/// Run an accessor half's compiled body `run` (at `code`) on `this` in the
/// evaluation `home` names (a class object, or a class's home word for the
/// first one).
pub(crate) fn call_at_home(home: f64, code: usize, this: f64, run: impl FnOnce(f64) -> f64) -> f64 {
    use crate::object::field_get_set::note_borrowed_receiver;
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    // An instance of this evaluation answers for itself.
    let brand = if crate::object::field_get_set::is_built_by_evaluation(this, home) {
        undefined
    } else if is_class_object_value(home) {
        let object = crate::value::JSValue::from_bits(home.to_bits()).as_pointer::<ObjectHeader>();
        let class_id = crate::object::object_member_class_id(object);
        enter_borrowed_method(class_id, code, Some(home), this);
        note_borrowed_receiver(this, home);
        home
    } else {
        let Some(class_id) = crate::object::class_method_home_id(home) else {
            return run(this);
        };
        enter_borrowed_method(class_id, code, None, this);
        if crate::object::private_evaluation_brand_value(this).is_some()
            || !is_instance_of_first_evaluation(this, class_id)
        {
            let first = crate::object::class_constructor_ref_value(class_id);
            note_borrowed_receiver(this, first);
            first
        } else {
            undefined
        }
    };
    let depth = crate::object::derived_super_binding_len();
    crate::object::private_lexical_brand_push_for(crate::exception::frame_mark(), brand, this);
    // `super` in an accessor reads its home from this frame.
    let _evaluation = push_active_class_evaluation(home);
    let result = run(this);
    crate::object::private_lexical_brand_pop();
    crate::object::derived_super_binding_truncate(depth);
    result
}

/// The home of the accessor half with body `code`, on the prototype `holder`
/// of class `class_id`: `None` when the body reads nothing of its evaluation.
pub(crate) fn accessor_home(class_id: u32, code: usize, holder: f64) -> Option<f64> {
    let decl = declarations::class_declaration(class_id)?;
    decl.members()
        .iter()
        .any(|m| m.code as usize == code && m.flags & declarations::CLASS_MEMBER_AT_HOME != 0)
        .then(|| {
            crate::object::field_get_set::class_evaluation_of(holder, class_id)
                .unwrap_or_else(|| crate::object::class_method_home_word(class_id))
        })
}
