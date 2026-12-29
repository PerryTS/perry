//! The static fields a perry/thread worker reads through a class value.
//!
//! Compiled code reads `C.x` from a slot of the process. A read by name
//! (`C["x"]`, a class held in a variable, an inherited static) asks the class's
//! function object instead, which every agent makes for itself, and only the
//! definition of the class, which a worker does not run, puts the fields there.
//! So a launch copies the fields and the worker defines them when it makes the
//! function object. A field it may not have becomes a getter that refuses, as
//! the compiled read does (`global_guard.rs`).

use std::collections::HashMap;

use super::{SerializedValue, agent_slots, deserialize_nanbox_on_current_thread};
use crate::closure::{ClosureHeader, JsThis};
use crate::codegen_abi::TAG_OTHER_AGENT;
use crate::object::inherited_evaluation::{declared_static_slots, define_static_field};
use crate::value::TAG_HOLE;

/// Class id to its declared static fields, sorted by name.
pub(crate) type ClassStatics = HashMap<u32, Vec<(String, SerializedValue)>>;

/// Add the declared static fields this agent's classes hold to `statics`.
pub(crate) fn copy_declared(statics: &mut ClassStatics) {
    for (class_id, name, slot) in declared_static_slots() {
        // SAFETY: a registered slot of the program, alive with this agent.
        let bits = unsafe { *(slot as *const u64) };
        let fields = statics.entry(class_id).or_default();
        let at = fields.binary_search_by(|(known, _)| known.cmp(&name));
        if bits == TAG_HOLE {
            // Deleted, or no plain property any more.
            if let Ok(at) = at {
                fields.remove(at);
            }
            continue;
        }
        // SAFETY: a live value of this agent.
        let copy = unsafe { agent_slots::copy(bits, false) };
        match at {
            Ok(at) => fields[at].1 = copy,
            Err(at) => fields.insert(at, (name, copy)),
        }
    }
}

/// Define `fields` on the function object of `class_id`, just made on this
/// worker in the no-collect scope of the caller.
pub(crate) fn define(class_id: u32, fields: &[(String, SerializedValue)]) {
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
