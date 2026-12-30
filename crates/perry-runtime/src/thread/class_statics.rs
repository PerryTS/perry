//! The static fields a perry/thread worker reads through a class value.
//!
//! Compiled code reads `C.x` from a slot of the process. A read by name
//! (`C["x"]`, a class held in a variable, an inherited static) asks the class's
//! function object instead, which every agent makes for itself, and only the
//! definition of the class, which a worker does not run, puts the fields there.
//! So a launch copies the fields and the worker defines them when it makes the
//! function object. A field it may not have becomes a getter that refuses, as
//! the compiled read does (`global_guard.rs`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use super::{SerializedValue, agent_slots, deserialize_nanbox_on_current_thread};
use crate::closure::{ClosureHeader, JsThis};
use crate::codegen_abi::TAG_OTHER_AGENT;
use crate::object::inherited_evaluation::{
    InheritedEvaluations, REPLAY_STATICS, adopt_inherited_evaluations, declared_static_slots,
    define_static_field, inherited_evaluations_for_spawn,
};
use crate::value::TAG_HOLE;

/// Class id to its declared static fields, in the order of the class body.
type ClassStatics = HashMap<u32, Vec<(String, SerializedValue)>>;

crate::perry_thread_local! {
    /// The static fields this worker's launch copied (`None` on an agent that
    /// evaluates its own module graph).
    static INHERITED: RefCell<Option<Arc<ClassStatics>>> = const { RefCell::new(None) };
}

/// What a worker's realm inherits of the classes of its spawner.
#[derive(Clone)]
pub(super) struct InheritedClasses(Arc<InheritedEvaluations>, Arc<ClassStatics>);

/// Copy, for a worker about to be spawned, what this agent sees of the classes.
pub(super) fn inherited_classes_for_spawn() -> InheritedClasses {
    let mut statics = INHERITED
        .with(|cell| cell.borrow().as_deref().cloned())
        .unwrap_or_default();
    copy_declared(&mut statics);
    InheritedClasses(inherited_evaluations_for_spawn(), Arc::new(statics))
}

/// Start the calling worker's realm with `classes`, before it makes any class.
pub(super) fn adopt_inherited_classes(classes: InheritedClasses) {
    let InheritedClasses(evaluations, statics) = classes;
    adopt_inherited_evaluations(evaluations);
    INHERITED.with(|cell| *cell.borrow_mut() = Some(statics));
    REPLAY_STATICS.set(replay);
}

fn replay(class_id: u32) {
    let statics = INHERITED.with(|cell| cell.borrow().clone());
    if let Some(fields) = statics.as_ref().and_then(|s| s.get(&class_id)) {
        define(class_id, fields);
    }
}

/// Put the declared static fields this agent's classes hold in `statics`.
fn copy_declared(statics: &mut ClassStatics) {
    for (class_id, slots) in declared_static_slots() {
        let fields = slots.into_iter().filter_map(|(name, slot)| {
            // SAFETY: a registered slot of the program, alive with this agent.
            let bits = unsafe { *(slot as *const u64) };
            // A hole: deleted, or no plain property any more.
            // SAFETY: a live value of this agent.
            (bits != TAG_HOLE).then(|| (name, unsafe { agent_slots::copy(bits, false) }))
        });
        statics.insert(class_id, fields.collect());
    }
}

/// Define `fields` on the function object of `class_id`, just made on this
/// worker in the no-collect scope of the caller.
fn define(class_id: u32, fields: &[(String, SerializedValue)]) {
    for (name, copy) in fields {
        if matches!(copy, SerializedValue::Inline(TAG_OTHER_AGENT)) {
            define_refusal(class_id, name);
            continue;
        }
        // SAFETY: a copy of a launch, read on the thread that uses it.
        let value = f64::from_bits(unsafe { deserialize_nanbox_on_current_thread(copy) });
        define_static_field(class_id, name, value);
    }
}

fn define_refusal(class_id: u32, name: &str) {
    let class = crate::object::class_name_for_id(class_id).unwrap_or_default();
    let what = format!("static field '{class}.{name}'");
    let getter = crate::closure::js_closure_alloc(crate::fn_info!(refused_static, 0), 1);
    let what = crate::string::js_string_from_bytes(what.as_ptr(), what.len() as u32);
    let what = crate::value::JSValue::string_ptr(what).bits();
    // SAFETY: a fresh closure with one capture, and nothing allocated since.
    unsafe { crate::closure::closure_install_boxed_captures(getter, &[what]) };
    let accessor = crate::object::accessor_pair::Accessor {
        get: crate::value::js_nanbox_pointer(getter as i64).to_bits(),
        ..Default::default()
    };
    crate::object::class_value::class_static_define_accessor(class_id, name, accessor, true, true);
}

extern "C" fn refused_static(closure: *const ClosureHeader, _this: JsThis) -> f64 {
    let what = crate::closure::js_closure_get_capture_bits(closure, 0);
    let mut short = [0; crate::value::SHORT_STRING_MAX_LEN];
    // SAFETY: the capture is a live string.
    unsafe {
        let what =
            crate::string::js_string_key_bytes(crate::value::JSValue::from_bits(what), &mut short)
                .unwrap_or_default();
        super::global_guard::refuse_object_read(what)
    }
}
