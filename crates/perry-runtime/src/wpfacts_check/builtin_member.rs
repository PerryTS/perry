//! The witness of a call the facts prove runs a built-in member's own body
//! (`ElisionFacts::native_member_calls`): the member the call reads is still
//! the function the realm made.
use super::{CHECKS, describe, report::Witness};

/// `family` a namespace's holder family: `<namespace>.<member>` is the
/// realm's own, a function or not, and so is `value` unless it is `undefined`.
/// `family` negative: `value` is a receiver and `value.<member>` a function
/// the runtime provides.
///
/// # Safety
/// `member` holds `member_len` bytes of UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn perry_verify_facts_builtin_member(
    value: f64,
    family: i64,
    member: *const u8,
    member_len: i64,
    site: i64,
    site_len: i64,
) {
    CHECKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // SAFETY: the site's static name.
    let member = unsafe { std::slice::from_raw_parts(member, member_len as usize) };
    let missed = match usize::try_from(family) {
        Ok(family) => crate::object::builtin_namespace::replaced_member(family, member, value),
        Err(_) => {
            // A nullish receiver throws in the call itself.
            let v = crate::JSValue::from_bits(value.to_bits());
            if v.is_undefined() || v.is_null() {
                return;
            }
            // The caller holds the receiver and its operands in registers.
            let _no_move = crate::gc::GcSuppressScope::new();
            // SAFETY: a live receiver value and a static name.
            let now = unsafe { crate::object::method_call::spec_get_value(value, member) };
            (!is_runtime_method(value, member, now)).then_some((
                "the receiver's member is not the runtime's function",
                value.to_bits(),
            ))
        }
    };
    if let Some((why, observed)) = missed {
        Witness::raw(site, site_len)
            .receiver(observed)
            .fail_static(format!("{why}: {}", describe(observed)))
    }
}

/// Is `now`, read as `receiver.<member>`, the function the runtime provides
/// there? A Buffer's methods share one body and tell their names apart by a
/// capture, which `is_builtin_function` rejects, so they are asked by the
/// identity of the member as born. Any other one is told from a built-in the
/// program put in its place by its `name`; one without a String there is taken
/// as it is.
fn is_runtime_method(receiver: f64, member: &[u8], now: f64) -> bool {
    use crate::object::native_module::callable_exports::{
        is_born_buffer_method, is_buffer_prototype_member,
    };
    let receiver = crate::JSValue::from_bits(receiver.to_bits());
    if receiver.is_pointer()
        && crate::buffer::is_node_buffer(receiver.as_pointer::<u8>() as usize)
        && let Ok(name) = std::str::from_utf8(member)
        && is_buffer_prototype_member(name)
    {
        return is_born_buffer_method(crate::JSValue::from_bits(now.to_bits()), name);
    }
    crate::builtin_write_guard::is_builtin_function(now)
        // SAFETY: a live function and a static name.
        && crate::process::module_value_to_string(unsafe {
            crate::object::method_call::spec_get_value(now, b"name")
        })
        .is_none_or(|name| name.as_bytes() == member)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(receiver: f64, name: &str) -> f64 {
        // SAFETY: a live receiver and a static name.
        unsafe { crate::object::method_call::spec_get_value(receiver, name.as_bytes()) }
    }

    #[test]
    fn a_buffer_method_is_the_one_born_under_its_name() {
        let _scope = crate::gc::GcSuppressScope::new();
        let buf = crate::buffer::js_buffer_alloc(4, 0);
        let buf = f64::from_bits(crate::JSValue::pointer(buf as *const u8).bits());
        for name in ["readUInt8", "writeUInt8", "equals", "slice", "toString"] {
            assert!(
                is_runtime_method(buf, name.as_bytes(), read(buf, name)),
                "{name}"
            );
        }
        // Another built-in in the member's place is not the member.
        for (name, other) in [("readUInt8", "readInt8"), ("equals", "toString")] {
            assert!(
                !is_runtime_method(buf, name.as_bytes(), read(buf, other)),
                "{name}"
            );
        }
        assert!(!is_runtime_method(buf, b"readUInt8", buf));
    }

    #[test]
    fn a_map_method_is_the_one_named_as_the_member() {
        let _scope = crate::gc::GcSuppressScope::new();
        let map = crate::map::js_map_alloc(4);
        let map = f64::from_bits(crate::JSValue::pointer(map as *const u8).bits());
        for name in ["get", "set", "has", "delete", "clear", "forEach"] {
            assert!(
                is_runtime_method(map, name.as_bytes(), read(map, name)),
                "{name}"
            );
        }
        assert!(!is_runtime_method(map, b"get", read(map, "has")));
    }
}
