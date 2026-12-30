//! Guarded class capture environments (`Expr::ClassEnvGet { guarded: true }`).
//!
//! A capturing class EXPRESSION inside a function body evaluates to a fresh
//! class object per evaluation, each carrying its own capture array
//! (`__perry_ctor_caps`). Its members read their captures from one set of
//! module-state slot globals owned by the class's FIRST evaluation. While the
//! class has had only that evaluation, the slots are the whole truth and
//! generated code reads them directly after one compare of the class's state
//! global against 0. A second evaluation — a CommonJS module body the runtime
//! re-runs (`module_require.rs`'s re-require of a loaded module) — sets the
//! state to 1; from then on generated code calls into this module, which
//! resolves the receiver's own evaluation and reads that evaluation's array
//! unless it is the owner.
//!
//! An instance names its evaluation through its birth shape. Constructor
//! return overrides retain the per-object metadata path. A static
//! `new` stamps it (`js_class_env_stamp`) once the class is in the multi-
//! evaluation state. An unstamped instance belongs to the first evaluation.

use std::collections::HashMap;

use crate::value::TAG_UNDEFINED;

struct ClassEnv {
    /// NaN-boxed class object of the first evaluation (0 = none yet). A GC
    /// root: see [`scan_class_env_roots_mut`].
    owner: u64,
    /// The class's state global (`0.0` = one evaluation, `1.0` = several).
    state: *mut f64,
    /// The slot globals, by capture index. Registered GC roots of their own.
    slots: Vec<*mut f64>,
}

crate::perry_thread_local! {
    static CLASS_ENVS: std::cell::RefCell<HashMap<u32, ClassEnv>> =
        std::cell::RefCell::new(HashMap::new());
}

fn with_env<R>(cid: u32, f: impl FnOnce(&mut ClassEnv) -> R) -> R {
    CLASS_ENVS.with(|envs| {
        let mut envs = envs.borrow_mut();
        let env = envs.entry(cid).or_insert_with(|| ClassEnv {
            owner: 0,
            state: std::ptr::null_mut(),
            slots: Vec::new(),
        });
        f(env)
    })
}

/// Forget the owning first evaluation of the guarded class environments of
/// the class ids in `[begin, end)`: their next evaluation owns the slots
/// again, as on first use. The registered state and slot globals stay (they
/// are static storage of the image). Returns how many owners were forgotten.
pub(crate) fn forget_class_env_owners_in_range(begin: u32, end: u32) -> usize {
    CLASS_ENVS.with(|envs| {
        let mut forgotten = 0;
        for (&cid, env) in envs.borrow_mut().iter_mut() {
            if cid >= begin && cid < end && env.owner != 0 {
                env.owner = 0;
                forgotten += 1;
            }
        }
        forgotten
    })
}

/// A perry/thread worker adopted the captures of class `cid`: they belong to an
/// evaluation of the spawning thread, and one made here has its own.
pub(crate) fn own_by_another_agent(cid: u32) {
    with_env(cid, |env| env.owner = crate::codegen_abi::TAG_OTHER_AGENT);
}

/// A perry/thread worker rebuilt the evaluation `class_value` of class `cid` with
/// its captures `caps`. The slots hold other copies of the same captures, so the
/// class takes these: a captured object, the class itself among them, stays one
/// object. A class evaluated more than once has refused slots, which stay.
pub(crate) unsafe fn adopt_evaluation(cid: u32, class_value: f64, caps: f64) {
    let refused = |bits: &u64| *bits == crate::codegen_abi::TAG_OTHER_AGENT;
    let slots = with_env(cid, |env| env.slots.clone());
    if slots
        .iter()
        .any(|slot| !slot.is_null() && refused(&(**slot).to_bits()))
    {
        js_class_env_evaluate(cid, class_value, caps);
    } else {
        with_env(cid, |env| env.owner = class_value.to_bits());
        publish_array(cid, caps);
    }
    let Some(known) = super::class_capture_words(cid) else {
        return;
    };
    if !known.iter().any(refused) {
        let caps = crate::value::JSValue::from_bits(caps.to_bits());
        let array = caps.as_pointer::<crate::array::ArrayHeader>();
        for index in 0..crate::array::js_array_length(array) {
            let value = crate::array::js_array_get_f64(array, index);
            super::set_class_capture_value(cid, index as usize, value.to_bits());
        }
    }
}

/// GC root scan for the owner class objects.
pub fn scan_class_env_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    CLASS_ENVS.with(|envs| {
        for env in envs.borrow_mut().values_mut() {
            if env.owner != 0 {
                visitor.visit_nanbox_u64_slot(&mut env.owner);
            }
        }
    });
}

/// Codegen FFI (module init): the class's state global.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_class_env_register_state(cid: u32, state: *mut f64) {
    with_env(cid, |env| env.state = state);
}

/// Codegen FFI (module init): slot global `index` of the class environment.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_class_env_register_slot(cid: u32, index: u32, slot: *mut f64) {
    with_env(cid, |env| {
        let index = index as usize;
        if env.slots.len() <= index {
            env.slots.resize(index + 1, std::ptr::null_mut());
        }
        env.slots[index] = slot;
    });
}

/// Store `value` into a registered root slot, with the incremental-mark root
/// barrier generated code uses for the same slots.
unsafe fn store_slot(slot: *mut f64, value: f64) {
    if slot.is_null() {
        return;
    }
    *slot = value;
}

/// Copy a capture array into the owner's slots.
unsafe fn publish_array(cid: u32, caps: f64) {
    let caps = crate::value::JSValue::from_bits(caps.to_bits());
    if !caps.is_pointer() {
        return;
    }
    let array = caps.as_pointer::<crate::array::ArrayHeader>();
    if array.is_null() {
        return;
    }
    let len = crate::array::js_array_length(array);
    let slots: Vec<*mut f64> = with_env(cid, |env| env.slots.clone());
    for (index, slot) in slots.into_iter().enumerate() {
        if (index as u32) < len {
            store_slot(slot, crate::array::js_array_get_f64(array, index as u32));
        }
    }
}

/// Codegen FFI: a guarded class evaluated, producing `class_value` with the
/// capture array `caps`. The first evaluation becomes the owner and publishes
/// its captures into the slots; any other one only moves the class into the
/// multi-evaluation state (its members then resolve per receiver).
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_class_env_evaluate(cid: u32, class_value: f64, caps: f64) {
    let owner = with_env(cid, |env| {
        if env.owner == 0 {
            env.owner = class_value.to_bits();
            true
        } else if env.owner == class_value.to_bits() {
            true
        } else {
            if !env.state.is_null() {
                *env.state = 1.0;
            }
            false
        }
    });
    if owner {
        publish_array(cid, caps);
    }
}

/// Codegen FFI: `class_value`'s capture array was refreshed (a captured
/// binding was assigned after the class evaluated). Only the owner's refresh
/// reaches the slots.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_class_env_refresh(cid: u32, class_value: f64, caps: f64) {
    if with_env(cid, |env| env.owner == class_value.to_bits()) {
        publish_array(cid, caps);
    }
}

/// The evaluation a member of class `cid` runs in. The candidates, in order,
/// are the ones `js_class_capture_value_for_receiver` uses: the method value's
/// own evaluation (extracted-method dispatch), the class object an ordinary
/// static dispatch found the member on, and the receiver. A class value (or
/// class ref) candidate is walked up its heritage to `cid`'s evaluation, so an
/// inherited static runs in its defining evaluation; an instance answers with
/// its recorded brand's ancestor for `cid`.
fn member_evaluation(receiver: f64, cid: u32) -> Option<u64> {
    let lexical = super::field_get_set::running_evaluation_value(cid, receiver);
    // A frame entered at the template's own class value names its first
    // evaluation: the owner. Only the frame says so; a static dispatch or a
    // receiver naming the template still walks to its own evaluation.
    if lexical.is_some_and(|brand| super::class_ref_id(brand) == Some(cid)) {
        let owner = with_env(cid, |env| env.owner);
        if owner != 0 {
            return Some(owner);
        }
    }
    let candidates = [
        lexical,
        super::static_private_owner_for(receiver, cid),
        Some(receiver),
    ];
    for candidate in candidates.into_iter().flatten() {
        if let Some(evaluation) = recorded_evaluation(candidate, cid) {
            return Some(evaluation.to_bits());
        }
    }
    subclass_instance_evaluation(receiver, cid)
}

fn recorded_evaluation(candidate: f64, cid: u32) -> Option<f64> {
    if super::class_registry::is_class_object_value(candidate)
        || super::class_ref_id(candidate).is_some()
    {
        super::capture_owner_for_template(candidate, cid)
    } else {
        super::field_get_set::class_evaluation_of(candidate, cid).or_else(|| {
            let own = super::field_get_set::private_evaluation_brand_value(candidate)?;
            super::capture_owner_for_template(own, cid)
        })
    }
}

/// Codegen FFI: the evaluation of class `cid` that owns the method a direct
/// call runs on `receiver` (its ordinary lookup found it there). A direct call
/// names no method value, and the caller's lexical evaluation is not the
/// callee's, so only the receiver answers; the template's own class otherwise.
#[unsafe(no_mangle)]
pub extern "C" fn js_class_direct_method_owner(receiver: f64, cid: u32) -> f64 {
    recorded_evaluation(receiver, cid)
        .or_else(|| subclass_instance_evaluation(receiver, cid).map(f64::from_bits))
        .unwrap_or_else(|| super::class_constructor_ref_value(cid))
}

/// An instance with no recorded brand whose own class is a SUBCLASS of the
/// guarded class: `class Other extends make("second") {}` then `new Other()`.
/// Only a static `new` of the guarded class itself stamps a brand, so such an
/// instance has none, and resolving it to "the first evaluation" is wrong (#11579).
/// Its class's heritage names the evaluation it extends — the same walk an
/// inherited static takes — so resolve it through the instance's class ref.
/// An instance of the guarded class itself stays unresolved (the owner).
pub(super) fn subclass_instance_evaluation(receiver: f64, cid: u32) -> Option<u64> {
    let value = crate::value::JSValue::from_bits(receiver.to_bits());
    if !value.is_pointer() || super::class_registry::is_class_object_value(receiver) {
        return None;
    }
    let object = value.as_pointer::<super::ObjectHeader>();
    if object.is_null() || !crate::value::addr_class::is_plausible_heap_addr(object as usize) {
        return None;
    }
    let own_cid = crate::object::object_member_class_id(object);
    if own_cid == 0 || own_cid == cid {
        return None;
    }
    let class_ref = super::class_constructor_ref_value(own_cid);
    super::class_ref_id(class_ref)?;
    super::capture_owner_for_template(class_ref, cid).map(f64::to_bits)
}

/// The capture array of a non-owner evaluation, or `None` for the owner.
fn foreign_caps(receiver: f64, cid: u32) -> Option<*mut crate::array::ArrayHeader> {
    let evaluation = member_evaluation(receiver, cid)?;
    if with_env(cid, |env| env.owner == evaluation)
        || !super::class_registry::is_class_object_value(f64::from_bits(evaluation))
    {
        return None;
    }
    let caps = super::js_object_get_own_field_or_undef(
        f64::from_bits(evaluation),
        b"__perry_ctor_caps".as_ptr(),
        17,
    );
    let caps = crate::value::JSValue::from_bits(caps.to_bits());
    if !caps.is_pointer() {
        return None;
    }
    let array = caps.as_pointer::<crate::array::ArrayHeader>() as *mut crate::array::ArrayHeader;
    (!array.is_null()).then_some(array)
}

/// Codegen FFI: the slow read, taken once the class has several evaluations.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_class_env_get(receiver: f64, cid: u32, index: u32) -> f64 {
    if let Some(array) = foreign_caps(receiver, cid) {
        return if index < crate::array::js_array_length(array) {
            crate::array::js_array_get_f64(array, index)
        } else {
            f64::from_bits(TAG_UNDEFINED)
        };
    }
    let slot = with_env(cid, |env| {
        env.slots
            .get(index as usize)
            .copied()
            .unwrap_or(std::ptr::null_mut())
    });
    if slot.is_null() {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        crate::thread::refuse_other_agent_capture(*slot)
    }
}

/// Codegen FFI: the slow write of a captured binding (see `js_class_env_get`).
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_class_env_set(receiver: f64, cid: u32, index: u32, value: f64) {
    if let Some(array) = foreign_caps(receiver, cid) {
        if index < crate::array::js_array_length(array) {
            crate::array::js_array_set_f64(array, index, value);
        }
        return;
    }
    let slot = with_env(cid, |env| {
        env.slots
            .get(index as usize)
            .copied()
            .unwrap_or(std::ptr::null_mut())
    });
    store_slot(slot, value);
}

/// Codegen FFI: the evaluation (class value) a member of class `cid` runs in,
/// or `undefined` when it cannot be resolved — which, like an unrecorded
/// instance, means the first evaluation.
#[unsafe(no_mangle)]
pub extern "C" fn js_class_env_current(receiver: f64, cid: u32) -> f64 {
    member_evaluation(receiver, cid)
        .map(f64::from_bits)
        .unwrap_or(f64::from_bits(TAG_UNDEFINED))
}

/// Codegen FFI: record `evaluation` as the evaluation of `instance`, built by
/// a static `new` of class `cid` while the class has several evaluations.
/// Returns the instance (materializing the evaluation holder may move it).
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_class_env_stamp(
    instance: f64,
    cid: u32,
    evaluation: f64,
) -> f64 {
    if with_env(cid, |env| env.owner == evaluation.to_bits())
        || !super::class_registry::is_class_object_value(evaluation)
    {
        return instance;
    }
    let value = crate::value::JSValue::from_bits(instance.to_bits());
    if !value.is_pointer() {
        return instance;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_nanbox_f64(instance);
    let evaluation = scope.root_nanbox_f64(evaluation);
    let Some(object) = super::prototype_chain::meta_capable_object(
        value.as_pointer::<super::ObjectHeader>() as usize,
    ) else {
        return instance;
    };
    let previous = super::shapes::object_evaluation_brand(object);
    let same_template = previous != 0
        && super::class_registry::is_class_object_value(f64::from_bits(previous))
        && crate::object::object_member_class_id(
            crate::value::JSValue::from_bits(previous).as_pointer::<super::ObjectHeader>(),
        ) == cid;
    if crate::object::object_member_class_id(object) == cid && !same_template {
        super::field_get_set::stamp_private_birth_evaluation_brand(
            object,
            evaluation.get_nanbox_f64(),
        );
    } else {
        // A constructor can return an existing receiver, including an instance
        // from another evaluation of the same template. Its birth stays intact.
        super::field_get_set::stamp_private_evaluation_brand(object, evaluation.get_nanbox_f64());
    }
    handle.get_nanbox_f64()
}

#[cfg(feature = "keepalive-anchors")]
mod keepalive {
    #[used(compiler)]
    static REGISTER_STATE: unsafe extern "C" fn(u32, *mut f64) = super::js_class_env_register_state;
    #[used(compiler)]
    static REGISTER_SLOT: unsafe extern "C" fn(u32, u32, *mut f64) =
        super::js_class_env_register_slot;
    #[used(compiler)]
    static EVALUATE: unsafe extern "C" fn(u32, f64, f64) = super::js_class_env_evaluate;
    #[used(compiler)]
    static REFRESH: unsafe extern "C" fn(u32, f64, f64) = super::js_class_env_refresh;
    #[used(compiler)]
    static GET: unsafe extern "C" fn(f64, u32, u32) -> f64 = super::js_class_env_get;
    #[used(compiler)]
    static SET: unsafe extern "C" fn(f64, u32, u32, f64) = super::js_class_env_set;
    #[used(compiler)]
    static STAMP: unsafe extern "C" fn(f64, u32, f64) -> f64 = super::js_class_env_stamp;
    #[used(compiler)]
    static CURRENT: extern "C" fn(f64, u32) -> f64 = super::js_class_env_current;
    #[used(compiler)]
    static DIRECT_OWNER: extern "C" fn(f64, u32) -> f64 = super::js_class_direct_method_owner;
}
