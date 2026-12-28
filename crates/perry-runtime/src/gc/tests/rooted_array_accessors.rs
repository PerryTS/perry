//! Named-array accessor rebinding must root both halves and the live owner.
use super::*;

extern "C" fn array_capture_getter(
    closure: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
) -> f64 {
    let cell = (crate::closure::js_closure_get_capture_bits(closure, 0) & POINTER_MASK)
        as *mut crate::r#box::Box;
    let owner = (crate::closure::js_closure_get_capture_bits(closure, 1) & POINTER_MASK)
        as *const crate::array::ArrayHeader;
    crate::r#box::js_box_get(cell) + f64::from(crate::array::js_array_length(owner))
}

extern "C" fn array_capture_setter(
    closure: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let cell = (crate::closure::js_closure_get_capture_bits(closure, 0) & POINTER_MASK)
        as *mut crate::r#box::Box;
    let owner = (crate::closure::js_closure_get_capture_bits(closure, 1) & POINTER_MASK)
        as *const crate::array::ArrayHeader;
    crate::r#box::js_box_set(
        cell,
        value + f64::from(crate::array::js_array_length(owner)),
    );
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// The allocation counter is gated by the runtime's cached profiling flag.
/// Enable the existing instrumentation for this single-threaded witness and
/// restore its prior state even when an assertion unwinds.
struct ClosureCountGuard(bool);

impl ClosureCountGuard {
    fn new() -> Self {
        Self(crate::promise::MT_PROFILE_ENABLED.swap(true, std::sync::atomic::Ordering::Relaxed))
    }
}

impl Drop for ClosureCountGuard {
    fn drop(&mut self) {
        crate::promise::MT_PROFILE_ENABLED.store(self.0, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Leaves room for exactly the selected number of clone allocations.
unsafe fn leave_rebind_space(clones: usize) -> usize {
    leave_nursery_bytes(
        clones * ((GC_HEADER_SIZE + crate::closure::closure_payload_size(2) + 7) & !7),
    )
}

fn nursery_block_remaining() -> usize {
    crate::arena::sync_inline_arena_state();
    let arena = unsafe { &*crate::arena::hot_arena() };
    let block = &arena.blocks[arena.current];
    block.size - block.offset
}

/// Fill the current nursery block with initialized, dead GC arrays, leaving
/// exactly `free` bytes, and return the next allocation's address. Naked arena
/// bytes are not padding: every walker must see a valid object header and payload.
/// Trigger arming happens AFTER padding, and no padding allocation collects.
unsafe fn leave_nursery_bytes(free: usize) -> usize {
    let cycles = copying_minor_cycles();
    let remaining = nursery_block_remaining();
    assert!(remaining >= free);
    let mut padding = remaining - free;
    let minimum = GC_HEADER_SIZE + std::mem::size_of::<crate::array::ArrayHeader>();
    while padding != 0 {
        assert!(padding >= minimum, "padding must fit a complete GC array");
        let mut total = padding.min(crate::gc::LARGE_OBJECT_THRESHOLD_BYTES);
        if padding - total != 0 && padding - total < minimum {
            total -= minimum;
        }
        let payload = total - GC_HEADER_SIZE;
        let raw = crate::arena::arena_alloc_gc_no_collect(payload, 8, GC_TYPE_ARRAY);
        assert!(!raw.is_null(), "padding must use the current nursery block");
        let arr = raw as *mut crate::array::ArrayHeader;
        let capacity = (payload - std::mem::size_of::<crate::array::ArrayHeader>()) / 8;
        (*arr).length = 0;
        (*arr).capacity = capacity as u32;
        (*arr).named = std::ptr::null_mut();
        let slots = arr.add(1) as *mut u64;
        for index in 0..capacity {
            slots.add(index).write(crate::value::TAG_HOLE);
        }
        crate::gc::layout_init_pointer_free(raw);
        padding -= total;
    }
    assert_eq!(
        copying_minor_cycles(),
        cycles,
        "padding is outside the clone window"
    );
    crate::arena::sync_inline_arena_state();
    let arena = &*crate::arena::hot_arena();
    let block = &arena.blocks[arena.current];
    assert_eq!(block.size - block.offset, free);
    block.data.add(block.offset + GC_HEADER_SIZE) as usize
}

unsafe fn assert_rebind_source(handle: &crate::gc::RuntimeHandle<'_>) {
    let header = addr_of(handle.get_nanbox_f64()) as *const crate::closure::ClosureHeader;
    assert_eq!(
        (*header).capture_count,
        crate::closure::CAPTURES_THIS_FLAG | 2
    );
    assert!(crate::closure::closure_reads_this_from_capture(header));
}

unsafe fn accessor_bag<'a>(
    scope: &'a RuntimeHandleScope,
    get: Option<f64>,
    set: Option<f64>,
) -> crate::gc::RuntimeHandle<'a> {
    let bag = scope.root_nanbox_f64(object_value(crate::object::js_object_alloc(0, 0)));
    for (name, value) in [("get", get), ("set", set)] {
        if let Some(value) = value {
            crate::object::js_object_set_property_key(
                bag.get_nanbox_f64(),
                string_value(name),
                value,
            );
        }
    }
    bag
}

unsafe fn check_array_pair(
    receiver: &crate::gc::RuntimeHandle<'_>,
    cell: &crate::gc::RuntimeHandle<'_>,
    name: &str,
) -> crate::object::AccessorDescriptor {
    let pair = crate::object::get_accessor_descriptor(addr_of(receiver.get_nanbox_f64()), name)
        .expect("accessor metadata must be filed at the refreshed owner");
    for bits in [pair.get, pair.set] {
        assert_ne!(bits, 0);
        let closure = (bits & POINTER_MASK) as *const crate::closure::ClosureHeader;
        assert_eq!(
            (*closure).capture_count,
            crate::closure::CAPTURES_THIS_FLAG | 2
        );
        assert_eq!(
            crate::closure::js_closure_get_capture_bits(closure, 0),
            cell.get_nanbox_u64()
        );
        assert_eq!(
            crate::closure::js_closure_get_capture_bits(closure, 1),
            receiver.get_nanbox_u64()
        );
    }
    assert_eq!(
        (*(*((pair.get & POINTER_MASK) as *const crate::closure::ClosureHeader)).info).code,
        array_capture_getter as *const u8
    );
    assert_eq!(
        (*(*((pair.set & POINTER_MASK) as *const crate::closure::ClosureHeader)).info).code,
        array_capture_setter as *const u8
    );
    let attrs =
        crate::object::get_property_attrs(addr_of(receiver.get_nanbox_f64()), name).unwrap();
    assert!(attrs.enumerable());
    assert!(attrs.configurable());
    assert!(!attrs.writable());
    assert_eq!(read_property(receiver.get_nanbox_f64(), name), 17.0);
    let key = string_value(name);
    crate::array::js_array_set_string_key(
        addr_of(receiver.get_nanbox_f64()) as *mut crate::array::ArrayHeader,
        string_ptr_of(key),
        29.0,
    );
    assert_eq!(
        crate::r#box::js_box_get(addr_of(cell.get_nanbox_f64()) as *mut crate::r#box::Box),
        29.0
    );
    assert_eq!(read_property(receiver.get_nanbox_f64(), name), 29.0);
    pair
}

#[test]
fn descriptor_snapshot_named_array_rebind_merge_through_public_entries() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    unsafe {
        for proxied in [false, true] {
            for reflect in [false, true] {
                let scope = RuntimeHandleScope::new();
                let receiver = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
                    crate::array::js_array_alloc(0) as i64,
                ));
                let cell = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
                    crate::r#box::js_box_alloc_bits(17.0f64.to_bits() as i64) as i64,
                ));
                let captures = [cell.get_nanbox_u64(), crate::value::TAG_UNDEFINED];
                let get = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
                    crate::closure::js_closure_alloc_init_boxed(
                        crate::fn_info!(array_capture_getter, 0),
                        crate::closure::CAPTURES_THIS_FLAG | 2,
                        captures.as_ptr(),
                    ) as i64,
                ));
                let set = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
                    crate::closure::js_closure_alloc_init_boxed(
                        crate::fn_info!(array_capture_setter, 1),
                        crate::closure::CAPTURES_THIS_FLAG | 2,
                        captures.as_ptr(),
                    ) as i64,
                ));
                let key = scope.root_nanbox_f64(string_value("public_named"));
                let target = scope.root_nanbox_f64(if proxied {
                    let handler =
                        scope.root_nanbox_f64(object_value(crate::object::js_object_alloc(0, 0)));
                    crate::proxy_hooks::proxy_new(
                        receiver.get_nanbox_f64(),
                        handler.get_nanbox_f64(),
                    )
                } else {
                    receiver.get_nanbox_f64()
                });
                let define = |bag: &crate::gc::RuntimeHandle<'_>| {
                    if reflect {
                        assert_eq!(
                            crate::proxy::js_reflect_define_property(
                                target.get_nanbox_f64(),
                                key.get_nanbox_f64(),
                                bag.get_nanbox_f64()
                            )
                            .to_bits(),
                            crate::value::TAG_TRUE
                        );
                    } else {
                        crate::object::js_object_define_property(
                            target.get_nanbox_f64(),
                            key.get_nanbox_f64(),
                            bag.get_nanbox_f64(),
                        );
                    }
                };
                let bag = accessor_bag(
                    &scope,
                    Some(get.get_nanbox_f64()),
                    Some(set.get_nanbox_f64()),
                );
                for flag in ["enumerable", "configurable"] {
                    crate::object::js_object_set_property_key(
                        bag.get_nanbox_f64(),
                        string_value(flag),
                        f64::from_bits(crate::value::TAG_TRUE),
                    );
                }
                define(&bag);
                let initial = crate::object::get_accessor_descriptor(
                    addr_of(receiver.get_nanbox_f64()),
                    "public_named",
                )
                .unwrap();
                define(&accessor_bag(&scope, Some(get.get_nanbox_f64()), None));
                let after_get = crate::object::get_accessor_descriptor(
                    addr_of(receiver.get_nanbox_f64()),
                    "public_named",
                )
                .unwrap();
                assert_eq!(
                    after_get.set, initial.set,
                    "omitted setter retains its rebound identity"
                );
                define(&accessor_bag(&scope, None, Some(set.get_nanbox_f64())));
                let after_set = crate::object::get_accessor_descriptor(
                    addr_of(receiver.get_nanbox_f64()),
                    "public_named",
                )
                .unwrap();
                assert_eq!(
                    after_set.get, after_get.get,
                    "omitted getter retains its rebound identity"
                );
                let generic = accessor_bag(&scope, None, None);
                crate::object::js_object_set_property_key(
                    generic.get_nanbox_f64(),
                    string_value("enumerable"),
                    f64::from_bits(crate::value::TAG_TRUE),
                );
                define(&generic);
                let after_generic = crate::object::get_accessor_descriptor(
                    addr_of(receiver.get_nanbox_f64()),
                    "public_named",
                )
                .unwrap();
                assert_eq!(after_generic.get, after_set.get);
                assert_eq!(after_generic.set, after_set.set);
                check_array_pair(&receiver, &cell, "public_named");
                define(&accessor_bag(
                    &scope,
                    Some(f64::from_bits(crate::value::TAG_UNDEFINED)),
                    None,
                ));
                let cleared_get = crate::object::get_accessor_descriptor(
                    addr_of(receiver.get_nanbox_f64()),
                    "public_named",
                )
                .unwrap();
                assert_eq!(cleared_get.get, 0);
                assert_eq!(cleared_get.set, after_set.set);
                assert_eq!(
                    read_property(receiver.get_nanbox_f64(), "public_named").to_bits(),
                    crate::value::TAG_UNDEFINED
                );
                define(&accessor_bag(
                    &scope,
                    Some(get.get_nanbox_f64()),
                    Some(f64::from_bits(crate::value::TAG_UNDEFINED)),
                ));
                let cleared_set = crate::object::get_accessor_descriptor(
                    addr_of(receiver.get_nanbox_f64()),
                    "public_named",
                )
                .unwrap();
                assert_ne!(cleared_set.get, 0);
                assert_eq!(cleared_set.set, 0);
                assert_eq!(
                    read_property(receiver.get_nanbox_f64(), "public_named"),
                    29.0
                );
                let attrs = crate::object::get_property_attrs(
                    addr_of(receiver.get_nanbox_f64()),
                    "public_named",
                )
                .unwrap();
                assert!(attrs.enumerable());
                assert!(attrs.configurable());
            }
        }
    }
}
