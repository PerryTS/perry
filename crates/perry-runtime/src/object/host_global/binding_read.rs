//! A compiled static global identifier read under a native host, first half:
//! the entered realm's [[GlobalObject]] (the global Environment Record's
//! binding object; HTML: the inner Window, an ordinary object) answers by its
//! own layout, through the same probe every ordinary read site asks.

/// The value of the global binding `key` on the entered realm's binding
/// object, or the hole when this read does not decide it: no binding-object
/// provider, no entered realm, or a probe that declines (an absent name, an
/// accessor whose getter must run, an exotic or array-backed receiver). The
/// probe answers only values that do not depend on the receiver (a data
/// property, an accessor without getter, a constant getter), so a hit is
/// exactly what the read of the outer `globalThis` (which forwards [[Get]] to
/// this object with the outer as receiver) returns; the caller takes that read
/// on the hole. Nothing is kept between calls: the object's shape decides each.
///
/// # Safety
/// `key_bits` is a STRING-tagged property atom and `hash` its creation hash,
/// as an emitted read site passes them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_global_binding_probe(key_bits: u64, hash: u64) -> f64 {
    let hole = f64::from_bits(crate::value::TAG_HOLE);
    let Some(binding) = super::binding_object() else {
        return hole;
    };
    let value = crate::value::JSValue::from_bits(binding.to_bits());
    if !value.is_pointer() {
        return hole;
    }
    let addr = (binding.to_bits() & crate::value::POINTER_MASK) as usize;
    if !crate::value::addr_class::is_above_handle_band(addr) {
        return hole;
    }
    let biased = addr.wrapping_sub(perry_abi::RECEIVER_HANDLE_FLOOR) as i64;
    unsafe {
        crate::object::layout_probe::perry_probe_get_binding(
            crate::object::shapes::ordinary_dir_addr(),
            biased,
            key_bits,
            hash,
        )
    }
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_GLOBAL_BINDING_PROBE: unsafe extern "C" fn(u64, u64) -> f64 =
    js_global_binding_probe;
