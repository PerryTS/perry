//! `new C(…)` of a class value at a site that has resolved `C` once. The steps of
//! [`construct_registered_class_ref_entry`] that can still have an effect, in
//! its order, with the arguments and captures laid out once, on the stack.

use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

/// Site word 0 of a class value; no shape has it.
const CLASS_VALUE: u64 = u64::MAX - 1;
/// Site word 1, above the class id: the constructor is the class's own and its
/// arguments, captures included, fit [`SLOTS`]. Storing another class clears it.
const DIRECT: u64 = 1 << 32;
/// Beside [`DIRECT`]: the class was looked at and keeps the general path.
const DECLINED: u64 = 1 << 33;
/// `this`, the parameters and the captures.
const SLOTS: usize = 24;

/// After the site has resolved class `cid`: may it construct directly?
pub(super) unsafe fn admit(site: *const AtomicU64, cid: u32, entry: Option<(usize, u32, u32)>) {
    let Some((_, params, caps)) = entry else {
        return;
    };
    // SAFETY: a site that resolved an entry is not null and has four words.
    let word = &*site.add(1);
    // Either bit: decided before.
    if word.load(Ordering::Relaxed) != cid as u64 {
        return;
    }
    let direct = caps <= params
        && (params as usize) < SLOTS
        && crate::object::class_constructors::constructor_takes_plain_arguments(cid);
    let verdict = if direct { DIRECT } else { DECLINED };
    word.store(cid as u64 | verdict, Ordering::Relaxed);
}

/// `None` leaves everything to the general path, before any effect.
#[inline]
pub(super) unsafe fn construct(
    func_value: f64,
    args_ptr: *const f64,
    args_len: usize,
    site: *const AtomicU64,
) -> Option<f64> {
    if site.is_null() || (*site).load(Ordering::Relaxed) != CLASS_VALUE {
        return None;
    }
    let word = (*site.add(1)).load(Ordering::Relaxed);
    if word & DIRECT == 0 {
        return None;
    }
    let header = crate::value::addr_class::pointer_value_header(func_value.to_bits())?;
    if header.obj_type != crate::gc::GC_TYPE_CLOSURE
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return None;
    }
    let closure = JSValue::from_bits(func_value.to_bits()).as_pointer();
    let cid = crate::object::class_value::class_closure_id_unchecked(closure)?;
    // An active evaluation around this call must be hidden from the body.
    if cid != word as u32 || super::super::class_evaluation_is_active() {
        return None;
    }
    let code = (*site.add(2)).load(Ordering::Relaxed) as usize;
    let signature = (*site.add(3)).load(Ordering::Relaxed);
    let (params, caps) = (signature as u32 as usize, (signature >> 32) as usize);
    Some(call_own_constructor(
        func_value,
        cid,
        (code, params, caps),
        args_ptr,
        args_len,
    ))
}

unsafe fn call_own_constructor(
    class: f64,
    cid: u32,
    (code, params, caps): (usize, usize, usize),
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    let given = if args_ptr.is_null() {
        &[][..]
    } else {
        std::slice::from_raw_parts(args_ptr, args_len)
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = scope.root_args(given);
    let class = scope.root_nanbox_f64(class);
    // The birth reads the numeric arguments before it allocates.
    let instance = scope.root_raw_mut_ptr(allocate_class_instance(cid, given).0);
    crate::gc::collection_point("construct.class_ref.birth");
    // Nothing below collects before the body.
    let new_target = class.get_nanbox_f64();
    let old_target = scope.root_new_target_save(crate::object::js_new_target_get());
    crate::object::js_new_target_set(new_target);
    let old_current =
        scope.root_nanbox_u64(CURRENT_NEW_TARGET.with(|value| value.replace(new_target.to_bits())));
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let mut slots = [undefined; SLOTS];
    let this = instance.with_mut_ptr::<ObjectHeader, _>(|instance| {
        crate::value::js_nanbox_pointer(instance as i64)
    });
    slots[0] = this;
    let user = params - caps;
    for (i, slot) in slots[1..=user].iter_mut().enumerate().take(args.len()) {
        *slot = args.at(i);
    }
    if caps != 0 {
        crate::object::class_constructors::copy_class_captures(cid, &mut slots[user + 1..=params]);
    }
    let brand = crate::object::private_evaluation_brand_value(this).unwrap_or(undefined);
    let super_depth = crate::object::derived_super_binding_len();
    crate::object::private_lexical_brand_push_for(crate::exception::frame_mark(), brand, this);
    let result = crate::abi_trampoline::call_all_f64(code, &slots[..=params]);
    crate::object::private_lexical_brand_pop();
    crate::object::derived_super_binding_truncate(super_depth);
    CURRENT_NEW_TARGET.with(|value| value.set(old_current.get_nanbox_u64()));
    crate::object::js_new_target_set(old_target.get_nanbox_f64());
    let this = instance.with_mut_ptr::<ObjectHeader, _>(|instance| {
        crate::value::js_nanbox_pointer(instance as i64)
    });
    if result.to_bits() != this.to_bits() && constructor_return_overrides_this(result) {
        return result;
    }
    this
}
