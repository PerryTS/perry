//! `Object.assign`: copy every own enumerable string- and symbol-keyed
//! property of a source onto a target through the ordinary `[[Set]]`, with
//! the spec's throw on a rejected set.
//!
//! Split out of `object/alloc.rs` (pure relocation). Shared state and helpers
//! remain in the parent `object` module and are reached via `use super::*;`.

use super::*;

/// `Object.assign(target, source)` for a single source: mutate `target` by
/// copying every own enumerable string-keyed AND symbol-keyed property from
/// `source`, returning `target`. Both args are NaN-boxed JSValues; the return
/// is `target` unchanged so the caller can chain successive sources and the
/// final returned value is the same pointer the user passed in (preserving
/// object identity, class_id, and the existing entries in the SYMBOL_PROPERTIES
/// side table — the bug from #590 was that the previous lowering allocated a
/// fresh object, breaking `result === target` and orphaning target's
/// symbol-keyed properties since the side table is keyed by raw pointer).
///
fn throw_object_assign_nullish_target() -> ! {
    let message = "Cannot convert undefined or null to object";
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_object_assign_validate_target(target_f64: f64) -> f64 {
    let target = JSValue::from_bits(target_f64.to_bits());
    if target.is_undefined() || target.is_null() {
        throw_object_assign_nullish_target();
    }
    js_object_coerce(target_f64)
}

pub(super) unsafe fn object_assign_set_string_key(
    define: bool,
    target: *mut ObjectHeader,
    target_is_array: bool,
    key_ptr: *const crate::StringHeader,
    value_f64: f64,
) {
    // DECISIONS 217: `Object.assign`'s Set(to, key, v) under a copied key
    // `"__proto__"` stops a program compiled under the assumption
    // (`proto_key_guard`). CopyDataProperties (`define`) is not a Set.
    if !define {
        crate::proto_key_guard::armed_check(
            f64::from_bits(JSValue::string_ptr(key_ptr as *mut _).bits()),
            "Object.assign copied the key \"__proto__\"",
        );
    }
    // `Object.assign(process.env, parsed)` — how `@next/env` loads `.env` files.
    // `process.env.X` READS lower to `js_getenv` (the real environment), so a
    // field stored on the cached env object leaves every read `undefined`: a
    // Next.js standalone server saw NONE of its `.env` config (myairank's
    // `DATABASE_URL` vanished, mysql2 then connected with an empty user and the
    // MySQL handshake timed out). Route the write through the env setter so it
    // lands where the reads look.
    //
    // This hook lives at the single write funnel rather than as an early exit in
    // `js_object_assign_one`, so every source shape still flows through the
    // decoding below: a primitive/array/proxy source is enumerated correctly,
    // and a nullish source is skipped per spec instead of throwing.
    if !target_is_array && crate::process::is_process_env_ptr(target as usize) {
        crate::process::set_environment(key_ptr, value_f64);
        return;
    }
    if !define {
        // Set(to, key, value, true) must walk inherited descriptors and invoke
        // setters with the target as receiver, including on non-extensible
        // targets. Preserve learned inline additions while physical room
        // remains; dictionaries use keyed assignment's guarded append. This
        // selects between complete setters, never grants write permission.
        let target_value = crate::value::js_nanbox_pointer(target as i64);
        let key_value = f64::from_bits(JSValue::string_ptr(key_ptr as *mut _).bits());
        let inline_room = !target_is_array
            && crate::value::addr_class::try_read_gc_header(target as usize).is_some_and(
                |header| {
                    crate::gc_type_is_object!(header.obj_type)
                        && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
                },
            )
            && !super::overflow::has_overflow(target)
            && (super::object_keys(target).count() as usize)
                < super::object_inline_capacity(target) as usize;
        // The built-in-member guard asked the source's keys before the copy
        // (`js_object_assign_one`), or the compiler read them: the complete
        // `[[Set]]`, not the run-time-key entry that asks again.
        if inline_room
            || crate::builtin_write_guard::may_name(key_value)
                && crate::builtin_write_guard::guards(target_value)
        {
            crate::proxy::js_put_value_set(target_value, key_value, value_f64, target_value, 1);
        } else {
            crate::object::property_ops::put_value::js_put_value_set_dynamic(
                crate::object::shapes::ordinary_dir_addr(),
                target_value,
                key_value,
                value_f64,
                1,
            );
        }
    } else if target_is_array {
        crate::array::js_array_set_string_key(
            target as *mut crate::array::ArrayHeader,
            key_ptr,
            value_f64,
        );
    } else {
        object_define_string_key(target, key_ptr, value_f64);
    }
}

/// CopyDataProperties' store: `CreateDataPropertyOrThrow(target, key, v)` on
/// the fresh object of a spread literal. The prototype chain is never asked;
/// the receiver shape answers the common case (`define_own_data`). When
/// nothing can intercept a write for the key, `[[Set]]` performs this exact
/// definition and is the path that teaches the lattice its key-add edge;
/// otherwise the general definition runs.
pub(crate) unsafe fn object_define_string_key(
    target: *mut ObjectHeader,
    key_ptr: *const crate::StringHeader,
    value_f64: f64,
) {
    let target_value = crate::value::js_nanbox_pointer(target as i64);
    let key_value = f64::from_bits(JSValue::string_ptr(key_ptr as *mut _).bits());
    if super::define_own_data::define_own_data_from_shape(target_value, key_value, value_f64)
        .is_some()
    {
        return;
    }
    if !super::descriptor_state::plain_data_write_may_intercept(target as usize, 0, key_value) {
        js_object_set_field_by_name(target, key_ptr, value_f64);
        return;
    }
    if !crate::proxy::create_data_property(target_value, key_value, value_f64) {
        crate::collection_iter::throw_type_error("Cannot define property on object literal");
    }
}

/// Copy a plain source whose SHAPE answers CopyDataProperties' questions:
/// its key list is the own string keys in order, its attribute summary proves
/// every one an enumerable data property (no accessor, so `[[Get]]` is the
/// slot and runs no code), and no per-object descriptor exists. Each value is
/// then read by its POSITION, and the key word the list holds is handed to the
/// store as is: no key is spelled, decoded or looked up by name on the source.
///
/// `false` (nothing copied) for anything else: a class instance or a
/// prototype object, a string wrapper, a dictionary, a URL view, an object
/// with descriptors or non-default attributes.
///
/// `held` is what the preflight of an assignment found
/// ([`positional_assign_target_is_safe`]); a definition does not read it.
///
/// # Safety
/// `tgt_h` roots the target object and `src_h` the source object.
unsafe fn copy_positional_source(
    define: bool,
    plan: PositionalPlan,
    held: u64,
    tgt_h: &crate::gc::RuntimeHandle<'_>,
    src_h: &crate::gc::RuntimeHandle<'_>,
    target_is_array: bool,
) -> bool {
    let (keys, key_count, hide_private) = match plan {
        PositionalPlan::Refused => return false,
        PositionalPlan::NoKeys => return true,
        PositionalPlan::Keys(keys, count, hide) => (keys, count, hide),
    };
    // A spread into a literal that held no key when the copy began: the
    // source's list names each key once, so every key is a creation and the
    // target is never searched for it.
    let target_keyless = define
        && !target_is_array
        && tgt_h.with_const_ptr::<ObjectHeader, _>(|t| target_holds_no_key(t));
    // An assignment asks the target's layout only for a key it adds.
    let mut by_layout = if define {
        !target_is_array
    } else {
        let first_added = held.trailing_ones() as usize;
        first_added < key_count.min(64)
            && tgt_h.with_const_ptr::<ObjectHeader, _>(|t| {
                let keys = crate::object::ObjectKeys::new(keys, key_count as u32);
                stores_by_layout(t, keys.get(first_added as u32).bits())
            })
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let keys_h = scope.root_raw_mut_ptr(keys);
    for i in 0..key_count {
        // The previous store may have allocated: every address is re-derived
        // from its root, and the read allocates nothing.
        let Some((key_val, value)) = src_h.with_const_ptr::<ObjectHeader, _>(|src| {
            keys_h.with_const_ptr::<crate::array::ArrayHeader, _>(|keys| {
                positional_entry(src, keys, key_count, i, hide_private)
            })
        }) else {
            continue;
        };
        let key_f64 = f64::from_bits(key_val.bits());
        // The definition roots its own operands before it can allocate and
        // a refusal is Leaf. Avoid a second handle scope around that store;
        // only the fallback's key materialization needs the value rooted here.
        // An assignment that adds a key is this definition too: the preflight
        // proved that no prototype intercepts it, no code of the program runs
        // before the last store, and a source names a key once. A key the
        // target holds keeps the general store, which finds its slot at once,
        // and so does `__proto__`, which has a check of its own there.
        if by_layout
            && (define
                || i < 64 && held >> i & 1 == 0 && !crate::proto_key_guard::key_is_proto(key_f64))
        {
            let stored = tgt_h.with_mut_ptr::<ObjectHeader, _>(|target| {
                let target = crate::value::js_nanbox_pointer(target as i64);
                if !define {
                    return super::layout_desc::family_store_chain_clear(target, key_f64, value)
                        || super::define_own_data::append_by_edge(target, key_f64, value)
                            .is_some();
                }
                if target_keyless {
                    super::define_own_data::define_own_data_absent(target, key_f64, value)
                } else {
                    super::define_own_data::define_own_data_from_shape(target, key_f64, value)
                }
                .is_some()
            });
            if stored {
                continue;
            }
            // The target's layout does not answer: do not ask for each key.
            by_layout = define;
        }
        let iter_scope = crate::gc::RuntimeHandleScope::new();
        let val_h = iter_scope.root_nanbox_f64(value);
        // The general store wants a heap key; an SSO key is materialized
        // (an allocation, so the value is read back through its root).
        let key_ptr =
            crate::value::js_get_string_pointer_unified(key_f64) as *const crate::StringHeader;
        if key_ptr.is_null() {
            continue;
        }
        let key_h = iter_scope.root_string_ptr(key_ptr);
        // Assign reaches this loop only after the all-keys preflight proved
        // strict [[Set]] an own-data overwrite/add for every source key, so
        // its store is the shape-answered PutValue funnel: the receiver
        // shape's own slot, or its learned transition under the shape's
        // prototype-chain fact.
        tgt_h.with_mut_ptr::<ObjectHeader, _>(|t| {
            key_h.with_const_ptr::<crate::StringHeader, _>(|k| {
                object_assign_set_string_key(define, t, target_is_array, k, val_h.get_nanbox_f64());
            })
        });
    }
    true
}

/// Can an assignment that no prototype intercepts go to `target` as a
/// definition? A plain record without an overflow table: no class instance, no
/// object the program or the runtime uses as a prototype, no built-in object
/// and not process.env, whose stores all have work of their own.
///
/// Asked first is whether the target's layout has an answer for `first_added`,
/// the first key the assignment adds: most targets that hold keys have none.
unsafe fn stores_by_layout(target: *const ObjectHeader, first_added: u64) -> bool {
    let Some(header) = crate::value::addr_class::try_read_gc_header(target as usize) else {
        return false;
    };
    if !super::layout_desc::family_store_admits(target)
        && !super::store_key::interned_key_for_store(f64::from_bits(first_added)).is_some_and(
            |key| {
                super::transition_cache_lookup(super::shapes::object_shape_stamp(target), key)
                    .is_some()
            },
        )
    {
        return false;
    }
    if crate::gc_type_is_not_object!(header.obj_type)
        || !super::shapes::object_is_plain_record(target)
        || super::overflow::has_overflow(target)
        || crate::process::is_process_env_ptr(target as usize)
        || crate::builtin_write_guard::guards(crate::value::js_nanbox_pointer(target as i64))
    {
        return false;
    }
    let meta = crate::meta_read!(crate::meta_obj_from_type!(
        target as *mut _,
        header.obj_type
    ));
    meta.is_null()
        || (*meta).flags
            & (super::OBJECT_META_FLAG_IS_PROTOTYPE
                | super::OBJECT_META_FLAG_EXOTIC_READ_RECEIVER
                | super::OBJECT_META_FLAG_NATIVE_ALIAS)
            == 0
}

/// Does `target`, an ordinary object, hold no own key: a shape with an empty
/// key list and no overflow table?
unsafe fn target_holds_no_key(target: *const ObjectHeader) -> bool {
    !super::overflow::has_overflow(target)
        && super::shapes::object_shape_record(target).is_some_and(|r| r.logical_key_count() == 0)
}

/// What [`positional_source_plan`] proves about a source.
#[derive(Clone, Copy)]
enum PositionalPlan {
    /// Not a source the shape answers for.
    Refused,
    /// A plain source with no keys: nothing to copy.
    NoKeys,
    /// Its key list, the count to copy, and whether any key can be hidden.
    Keys(*mut crate::array::ArrayHeader, usize, bool),
}

/// The ordinary object that a copy can read in place of `source`, a Date, an
/// Error, a Map, a Set, a Promise or a Temporal value: the bag of the
/// properties a program added, when each is enumerable data. `None` for a bag
/// with a getter or a hidden key, for no bag, and for every other source.
///
/// # Safety
/// `source` is any live value. Allocates nothing.
unsafe fn plain_property_bag(source: f64) -> Option<f64> {
    let (addr, kind) = super::exotic_expando::exotic_expando_kind_of_value(source)?;
    let bag = super::exotic_expando::property_bag(addr);
    (!bag.is_null()
        && !matches!(positional_source_plan(bag), PositionalPlan::Refused)
        && super::exotic_expando::bag_lists_own_enumerable_keys(kind, addr, bag))
    .then(|| crate::value::js_nanbox_pointer(bag as i64))
}

/// The key list of the bag of `source` and its length, when that list is what
/// [[OwnPropertyKeys]] answers for `source`: a [`plain_property_bag`] without an
/// array index, which goes first, and without a symbol, which goes last. A
/// later store gives the bag another list, and does not edit this one.
///
/// # Safety
/// `source` is any live value. Allocates nothing.
unsafe fn plain_bag_keys(source: f64) -> Option<(*mut crate::array::ArrayHeader, u32)> {
    let bag = JSValue::from_bits(plain_property_bag(source)?.to_bits());
    let bag = bag.as_pointer::<ObjectHeader>();
    let PositionalPlan::Keys(keys, count, _) = positional_source_plan(bag) else {
        return None;
    };
    let view = super::ObjectKeys::new(keys, count as u32);
    let ordered = super::shapes::object_shape_record(bag)
        .is_some_and(|record| record.enum_bits() & super::key_attrs::ENUM_INDEX_KEY == 0)
        && (0..count as u32).all(|i| view.get(i).is_any_string());
    ordered.then_some((keys, count as u32))
}

/// Can `Object.assign` use the positional source copy without changing the
/// result of strict `Set(target, key, value, true)` for any string key in the
/// plan?
///
/// The proof is entirely shape-owned. The target is an extensible ordinary
/// object. For every source key, an own target property must be writable data;
/// otherwise every ordinary object on the actual prototype chain is checked
/// until the key is found (writable data permits the receiver add; an accessor
/// or read-only data property refuses the fast path). An unshaped/exotic/proxy
/// hop is uncertainty and therefore a refusal. No store occurs until all keys
/// pass, so falling back cannot observe a partially copied target.
///
/// `None` refuses. The answer has a bit for each of the first 64 source keys
/// that the target holds in its layout. For a target with an overflow table
/// with entries every bit is set: each key takes the general store, which
/// asks the table as it is at that store.
unsafe fn positional_assign_target_is_safe(
    target: *mut ObjectHeader,
    target_is_array: bool,
    plan: PositionalPlan,
) -> Option<u64> {
    if target_is_array {
        return None;
    }
    let header = crate::value::addr_class::try_read_gc_header(target as usize)?;
    let target_shape = super::shapes::object_shape_descriptor(target)?;
    const BLOCKING: u16 = crate::gc::OBJ_FLAG_FROZEN
        | crate::gc::OBJ_FLAG_SEALED
        | crate::gc::OBJ_FLAG_NO_EXTEND
        | crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO;
    if crate::gc_type_is_not_object!(header.obj_type)
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        || header._reserved & BLOCKING != 0
        || target_shape.object_kind != super::shapes::ShapeObjectKind::Ordinary
    {
        return None;
    }

    let (source_keys, key_count) = match plan {
        PositionalPlan::Refused => return None,
        PositionalPlan::NoKeys => return Some(0),
        PositionalPlan::Keys(keys, count, _) => (keys, count),
    };
    // `Object.prototype` as it was born intercepts one key, `__proto__`.
    let default_chain = target_shape.proto_id == super::shapes::PROTO_ID_DEFAULT
        && !super::descriptor_state::object_proto_may_intercept_any();
    let mut prototype_keys = [std::mem::MaybeUninit::uninit(); 64];
    let prototype_count = if default_chain {
        0
    } else {
        positional_prototype_shape_keys(target as usize, &mut prototype_keys)?
    };
    // A table with an entry lists every own key, those in a slot of the layout
    // too. An object that keeps index keys as elements is `OrdinaryIndexed`,
    // which the check of the kind above refused. In any other target the
    // layout names every key.
    let table = super::overflow::table(target);
    let in_table = !table.is_null() && (*table).length != 0;
    // A key a layout lists ahead of its first store is absent while its slot
    // holds the hole. Without a present key no source key is looked up here.
    let target_keys = super::object_keys(target);
    let view = super::key_view::KeyView::with_keys(target, target_keys);
    let holds_keys = table.is_null() && (0..target_keys.count()).any(|at| view.present(at));
    let mut held = if in_table { u64::MAX } else { 0 };
    for i in 0..key_count {
        let key = crate::object::ObjectKeys::new(source_keys, key_count as u32).get(i as u32);
        if !key.is_any_string() {
            return None;
        }
        let intercepted =
            || default_chain && crate::proto_key_guard::key_is_proto(f64::from_bits(key.bits()));
        if !holds_keys && !in_table && prototype_count == 0 {
            if intercepted() {
                return None;
            }
            continue;
        }
        let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let key_bytes = crate::string::js_string_key_bytes(key, &mut sso)?;

        if holds_keys
            && let Some(pos) =
                crate::object::keys_find_slot_by_bytes(target_keys, target_keys.count(), key_bytes)
            && view.present(pos)
        {
            let entry = super::key_attrs::keys_entry(target_keys.arr(), pos);
            if !super::key_attrs::entry_is_plain_writable_data(entry) {
                return None;
            }
            if i < 64 {
                held |= 1 << i;
            }
            continue;
        }
        if in_table && let Some(at) = super::overflow::find_key(table, key.bits(), key_bytes) {
            let entry = *super::overflow::attrs_at(table, at) as u8;
            if !super::key_attrs::entry_is_plain_writable_data(entry) {
                return None;
            }
            continue;
        }
        if intercepted() {
            return None;
        }
        for keys in &prototype_keys[..prototype_count] {
            let keys = *keys.assume_init_ref();
            if keys.is_null() {
                continue;
            }
            if let Some(pos) = crate::object::keys_find_slot_by_bytes(keys, keys.count(), key_bytes)
            {
                let entry = super::key_attrs::keys_entry(keys.arr(), pos);
                if !super::key_attrs::entry_is_plain_writable_data(entry) {
                    return None;
                }
                break;
            }
        }
    }
    Some(held)
}

/// Snapshot the receiver's ordinary prototype chain as shape-owned key lists.
/// A non-ordinary hop may carry behavior not represented by such a list, so it
/// refuses the positional proof. Resolving an unmaterialized realm-default
/// prototype may allocate its shape-only sentinel; it runs no user code and
/// suppresses moving collection while the caller's raw operands are live.
unsafe fn positional_prototype_shape_keys(
    receiver: usize,
    out: &mut [std::mem::MaybeUninit<crate::object::ObjectKeys>; 64],
) -> Option<usize> {
    let mut proto = positional_shape_prototype(receiver as *const ObjectHeader)?;
    for (depth, slot) in out.iter_mut().enumerate() {
        let Some(addr) = proto else {
            return Some(depth);
        };
        let header = crate::value::addr_class::try_read_gc_header(addr)?;
        // A hop with an overflow holds keys and attributes its layout does
        // not list (object model step 4): no positional proof.
        if crate::gc_type_is_not_object!(header.obj_type)
            || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
            || header._reserved & crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO != 0
            || super::overflow::has_overflow(addr as *const ObjectHeader)
        {
            return None;
        }
        let obj = addr as *const ObjectHeader;
        let shape = super::shapes::object_shape_descriptor(obj)?;
        // Only store-admissible ordinary shapes own the whole string-keyed
        // answer. The intrinsic Object.prototype is deliberately unmarked,
        // but its reflected accessors/data attributes still live in its
        // shape, so it is the one ordinary-layout root admitted explicitly.
        let canonical_object_proto = crate::array::object_prototype_addr_matches(addr);
        if shape.object_kind != super::shapes::ShapeObjectKind::Ordinary
            && !(canonical_object_proto && shape.object_kind.is_ordinary_layout())
        {
            return None;
        }
        // GC_STORE_AUDIT(STACK): `out` is the caller's on-stack snapshot, not
        // GC-managed storage; no collection runs while the proof reads it.
        // A shape with no accessor or read-only data key cannot intercept
        // any source key. Keep walking its prototype, but do not re-look up
        // names in a list whose summary already proves every match harmless.
        slot.write(
            if shape.summary & super::key_attrs::SUMMARY_BLOCKS_STORE == 0 {
                super::ObjectKeys::NONE
            } else {
                super::object_keys(obj)
            },
        );
        proto = positional_shape_prototype(obj)?;
    }
    None
}

/// Resolve one ordinary object's next prototype directly from the prototype
/// identity carried by its shape. `None` is uncertainty; `Some(None)` is the
/// end of chain. This deliberately does not call the general reflective
/// `getPrototypeOf` machinery: class-implied/per-object identities have no
/// shape-owned pointer word and therefore refuse this fast path.
unsafe fn positional_shape_prototype(obj: *const ObjectHeader) -> Option<Option<usize>> {
    crate::value::addr_class::try_read_gc_header(obj as usize)?;
    let shape = super::shapes::object_shape_descriptor(obj)?;
    if shape.proto_id == super::shapes::PROTO_ID_NULL {
        return Some(None);
    }
    if shape.proto_id == super::shapes::PROTO_ID_DEFAULT {
        let intrinsic = crate::object::ensure_object_prototype_shape() as usize;
        if intrinsic == 0 {
            return None;
        }
        return Some((intrinsic != obj as usize).then_some(intrinsic));
    }
    let bits = super::shapes::object_prototype_word(obj);
    if bits == 0 {
        return None;
    }
    if bits == crate::value::TAG_NULL {
        return Some(None);
    }
    let value = JSValue::from_bits(bits);
    if !value.is_pointer() {
        return None;
    }
    let addr = value.as_pointer::<u8>() as usize;
    crate::value::addr_class::is_above_handle_band(addr).then_some(Some(addr))
}

/// The checks [`copy_positional_source`] makes once, on the source as it is
/// before any store. Allocates nothing.
///
/// # Safety
/// `src` is a live heap object.
unsafe fn positional_source_plan(src: *const ObjectHeader) -> PositionalPlan {
    let src_raw = src as usize;
    let Some(header) = crate::value::addr_class::try_read_gc_header(src_raw) else {
        return PositionalPlan::Refused;
    };
    if crate::object_lacks_meta_word!(header.obj_type)
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        || header._reserved
            & (crate::gc::OBJ_FLAG_HAS_DESCRIPTORS | crate::gc::OBJ_FLAG_STABLE_TOMBSTONES)
            != 0
    {
        return PositionalPlan::Refused;
    }
    let class_id = (*src).class_id;
    if (class_id != 0 && !super::shapes::object_is_plain_record(src))
        || super::overflow::has_overflow(src)
        || super::string_wrapper::length(src_raw).is_some()
        || (class_id == 0
            && crate::object::url_layout::is_url_object_shape(src as *mut ObjectHeader))
    {
        return PositionalPlan::Refused;
    }
    let meta = crate::meta_read!(crate::meta_obj_from_type!(src as *mut _, header.obj_type));
    if !meta.is_null()
        && (*meta).flags
            & (super::OBJECT_META_FLAG_IS_PROTOTYPE | super::OBJECT_META_FLAG_EXOTIC_READ_RECEIVER)
            != 0
    {
        return PositionalPlan::Refused;
    }
    let Some(shape) = super::shapes::object_shape_descriptor(src) else {
        return PositionalPlan::Refused;
    };
    // A private field is a non-enumerable entry (#11791), so the summary
    // gate refuses a source carrying one; it is named here all the same.
    if !shape.object_kind.is_ordinary_layout()
        || super::key_attrs::object_summary(src)
            & (super::key_attrs::SUMMARY_ACCESSOR
                | super::key_attrs::SUMMARY_NON_ENUMERABLE
                | super::key_attrs::SUMMARY_PRIVATE
                | super::key_attrs::SUMMARY_HOLES)
            != 0
    {
        return PositionalPlan::Refused;
    }
    let keys = super::object_keys(src);
    if keys.is_null() {
        return PositionalPlan::NoKeys;
    }
    let key_count =
        (keys.count() as usize).min(crate::array::keys_array_len_capped_to_capacity(keys.arr()));
    // The shape answers for every key at once whether any can be hidden
    // (#11791), as for the general enumeration below; no store into the
    // target changes the source's shape.
    let hide_private = crate::object::field_get_set::own_keys_may_hide(src);
    PositionalPlan::Keys(keys.arr(), key_count, hide_private)
}

/// The `i`th own string key of a positional source and its value, read by
/// position (`None` for a key that is not a string or is hidden). Allocates
/// nothing.
///
/// # Safety
/// `src` is a live heap object and `keys` its key list of at least
/// `key_count` entries.
unsafe fn positional_entry(
    src: *const ObjectHeader,
    keys: *const crate::array::ArrayHeader,
    key_count: usize,
    i: usize,
    hide_private: bool,
) -> Option<(crate::JSValue, f64)> {
    // The plan capped this snapshot to the keys array's length and capacity.
    // This is an internal key list, not a JavaScript array read: stores can
    // replace the source's list, but cannot edit this rooted snapshot.
    debug_assert!(i < key_count);
    let key_val = crate::object::ObjectKeys::new(keys.cast_mut(), key_count as u32).get(i as u32);
    if !key_val.is_any_string()
        || (hide_private && crate::object::field_get_set::own_slot_hidden(src, i as u32, key_val))
    {
        return None;
    }
    let alloc_limit = crate::object::object_inline_capacity(src) as usize;
    let i = crate::object::key_attrs::key_storage_slot(keys, i as u32) as usize;
    let value = if i < alloc_limit {
        std::ptr::read(
            (src as *const u8).add(std::mem::size_of::<ObjectHeader>() + i * 8) as *const f64,
        )
    } else {
        f64::from_bits(super::js_object_get_field(src, i as u32).bits())
    };
    Some((key_val, value))
}

/// Copy a primitive string source: its own enumerable properties are its
/// UTF-16 code units, data properties `0` and up (ECMA-262 10.4.3).
unsafe fn object_assign_string_source(
    define: bool,
    target: *mut ObjectHeader,
    target_is_array: bool,
    source_f64: f64,
) {
    // A copy: every step below can collect, and a store can run user code.
    let units = crate::string::code_units(source_f64);
    let scope = crate::gc::RuntimeHandleScope::new();
    let tgt_h = scope.root_raw_mut_ptr(target);
    if !target_is_array && takes_index_keys(target, units.len(), define) {
        fill_elements_with_units(&tgt_h, &units, |_| true);
        return;
    }
    for (index, &unit) in units.iter().enumerate() {
        let iter_scope = crate::gc::RuntimeHandleScope::new();
        let value_h = iter_scope.root_nanbox_f64(crate::string::code_unit_value(unit));
        let key = index.to_string();
        let key_h = iter_scope.root_string_ptr(crate::string::js_string_from_bytes(
            key.as_ptr(),
            key.len() as u32,
        ));
        tgt_h.with_mut_ptr::<ObjectHeader, _>(|t| {
            key_h.with_const_ptr::<crate::StringHeader, _>(|k| {
                object_assign_set_string_key(
                    define,
                    t,
                    target_is_array,
                    k,
                    value_h.get_nanbox_f64(),
                )
            })
        });
    }
}

/// Can `target` take `count` new index keys, `0` and up, straight as elements?
/// It holds no index key, and nothing sees the stores: a definition
/// (`define`) never asks the prototype, and a [[Set]] finds only a pristine
/// `Object.prototype` or none.
unsafe fn takes_index_keys(target: *mut ObjectHeader, count: usize, define: bool) -> bool {
    use crate::array::plain_elements;
    if count == 0
        || count > plain_elements::PLAIN_ELEMENTS_MAX_INDEX as usize
        || !crate::value::addr_class::try_read_gc_header(target as usize).is_some_and(|header| {
            crate::gc_type_is_object!(header.obj_type)
                && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
        })
        || !plain_elements::admits_store(target, 0)
        || crate::process::is_process_env_ptr(target as usize)
    {
        return false;
    }
    define
        || super::shapes::object_shape_record(target).is_some_and(|record| {
            match record.proto_id() {
                super::shapes::PROTO_ID_NULL => true,
                super::shapes::PROTO_ID_DEFAULT => {
                    !super::descriptor_state::object_proto_may_intercept_any()
                }
                _ => false,
            }
        })
}

/// Give `object`, which can take them ([`takes_index_keys`]), the code units
/// for whose index `kept` holds as elements.
unsafe fn fill_elements_with_units(
    object: &crate::gc::RuntimeHandle<'_>,
    units: &[u16],
    kept: impl Fn(usize) -> bool,
) {
    use crate::array::plain_elements;
    object.with_mut_ptr::<ObjectHeader, _>(|o| plain_elements::reserve(o, units.len() as u32));
    for (index, &unit) in units.iter().enumerate() {
        if kept(index) {
            // The string of a unit can collect: take the object after it.
            let (value, o) =
                object.across_mut::<ObjectHeader, _>(|| crate::string::code_unit_value(unit));
            plain_elements::fill(o, index as u32, value);
        }
    }
    let dense = (0..units.len()).take_while(|&index| kept(index)).count();
    object.with_mut_ptr::<ObjectHeader, _>(|o| plain_elements::filled(o, dense as u32));
}

/// Whether `[[GetOwnProperty]](key)` of `source` is an enumerable property. A
/// Proxy's trap is user code, so the caller roots both across the call.
pub(crate) unsafe fn own_property_is_enumerable(source: f64, key: f64) -> bool {
    use super::descriptors::OwnProperty;
    if is_builtin_error_stack(source, key) {
        return false;
    }
    match super::descriptors::own_property(source, key) {
        Some(OwnProperty::Data(_, attrs) | OwnProperty::Accessor(_, _, attrs)) => {
            attrs.enumerable()
        }
        Some(OwnProperty::Public(desc)) => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let desc_h = scope.root_nanbox_f64(desc);
            let ek = crate::string::static_key_atom(b"enumerable");
            let desc_ptr = (desc_h.get_nanbox_f64().to_bits() & crate::value::POINTER_MASK)
                as *const ObjectHeader;
            !desc_ptr.is_null()
                && crate::value::js_is_truthy(crate::object::js_object_get_field_by_name_f64(
                    desc_ptr, ek,
                )) != 0
        }
        None => false,
    }
}

/// Is `key` the `stack` of an Error that the program neither stored nor
/// redefined? It is not enumerable, and its descriptor would format the trace.
pub(crate) unsafe fn is_builtin_error_stack(source: f64, key: f64) -> bool {
    use super::exotic_expando::{ExoticKind, exotic_expando_kind_of_value, value_lookup};
    let Some((addr, kind @ ExoticKind::Error)) = exotic_expando_kind_of_value(source) else {
        return false;
    };
    let mut short = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    crate::string::js_string_key_bytes(JSValue::from_bits(key.to_bits()), &mut short)
        == Some(b"stack".as_slice())
        && super::get_property_attrs(addr, "stack").is_none()
        && super::get_accessor_descriptor(addr, "stack").is_none()
        && value_lookup(kind, addr, "stack").is_none()
}

/// Copy own enumerable properties via [[OwnPropertyKeys]], [[GetOwnProperty]]
/// and [[Get]], in spec order. This handles ordinary and Proxy sources alike;
/// getters, target setters and traps can change the source between keys.
unsafe fn object_assign_enumerated_source(
    define: bool,
    target: *mut ObjectHeader,
    target_is_array: bool,
    source_f64: f64,
) {
    copy_enumerated_source(define, target, target_is_array, source_f64, None);
}

/// The object an object-rest pattern binds for a primitive string. A string's
/// own properties are its code units, enumerable data properties `0` and up,
/// and `length`, which is not enumerable. No code of the program can run, so
/// the units go straight into the elements of the new object. A string longer
/// than an elements store takes [`rest_by_key`].
pub(super) unsafe fn rest_of_string(source: f64, left_out: LeftOut<'_>) -> *mut ObjectHeader {
    use crate::array::plain_elements;
    // Nothing collects before the allocation of the new object, and neither
    // the string nor the names are read after it.
    let units = crate::string::code_units(source);
    if units.len() > plain_elements::PLAIN_ELEMENTS_MAX_INDEX as usize {
        return rest_by_key(source, left_out);
    }
    let indices = left_out.indices();
    let kept = |index: usize| !indices.contains(&(index as u32));
    let rest = super::js_object_alloc_plain(0);
    if !(0..units.len()).any(kept) {
        return rest;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let rest_h = scope.root_raw_mut_ptr(rest);
    let (_, rest) =
        rest_h.across_mut::<ObjectHeader, _>(|| fill_elements_with_units(&rest_h, &units, kept));
    rest
}

/// The object an object-rest pattern binds for a source whose properties are
/// not all slots of its key list: CopyDataProperties without the names and
/// symbols of `left_out`.
pub(super) unsafe fn rest_by_key(source: f64, left_out: LeftOut<'_>) -> *mut ObjectHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let source_h = scope.root_nanbox_f64(js_object_coerce(source));
    let rest_h = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
    let (_, rest) = rest_h.across_mut::<ObjectHeader, _>(|| {
        rest_h.with_mut_ptr::<ObjectHeader, _>(|rest| {
            let source = source_h.get_nanbox_f64();
            copy_enumerated_source(true, rest, false, source, Some(left_out))
        })
    });
    rest
}

/// The keys an object-rest pattern names, which its rest object lacks.
#[derive(Clone, Copy)]
pub(super) enum LeftOut<'a> {
    /// A rooted array of strings and symbols, or null, and its length.
    List(&'a crate::gc::RuntimeHandle<'a>, u32),
    /// The names of a pattern without a computed key.
    Names(&'a [&'static [u8]]),
}

impl LeftOut<'_> {
    /// Neither the reads nor a comparison in `test` can collect.
    #[inline(always)]
    unsafe fn any_listed(self, mut test: impl FnMut(JSValue) -> bool) -> bool {
        let LeftOut::List(list, count) = self else {
            return false;
        };
        list.with_const_ptr::<crate::array::ArrayHeader, _>(|list| {
            (0..count).any(|i| test(crate::array::js_array_get(list, i)))
        })
    }

    #[inline(always)]
    pub(super) unsafe fn has_name(self, name: &[u8]) -> bool {
        match self {
            LeftOut::Names(names) => names.contains(&name),
            LeftOut::List(..) => {
                self.any_listed(|entry| crate::string::js_string_key_matches_bytes(entry, name))
            }
        }
    }

    pub(super) unsafe fn has_symbol(self, symbol: JSValue) -> bool {
        self.any_listed(|entry| entry.bits() == symbol.bits())
    }

    /// The names that are array indices.
    unsafe fn indices(self) -> Vec<u32> {
        let index = super::canonical_array_index_bytes;
        if let LeftOut::Names(names) = self {
            return names.iter().filter_map(|name| index(name)).collect();
        }
        let mut indices = Vec::new();
        self.any_listed(|entry| {
            let mut short = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            let name = crate::string::js_string_key_bytes(entry, &mut short);
            indices.extend(name.and_then(index));
            false
        });
        indices
    }
}

/// Is `key`, a string or a symbol, one that `left_out` names?
unsafe fn rest_excludes(left_out: LeftOut<'_>, key: JSValue) -> bool {
    let mut short = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    match crate::string::js_string_key_bytes(key, &mut short) {
        Some(name) => left_out.has_name(name),
        None => left_out.has_symbol(key),
    }
}

/// [`object_assign_enumerated_source`] that skips the keys in `excluded`
/// before it asks the source for their descriptors.
unsafe fn copy_enumerated_source(
    define: bool,
    target: *mut ObjectHeader,
    target_is_array: bool,
    source_f64: f64,
    excluded: Option<LeftOut<'_>>,
) {
    // Snapshot all own keys before any getter or target setter runs. Recheck
    // each descriptor below: earlier user code may delete or redefine a key.
    let scope = crate::gc::RuntimeHandleScope::new();
    // The boxed word, not the raw address: a native handle's id is no
    // address, and its tag is what keeps the collector off it.
    let tgt_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(target as i64));
    let source_h = scope.root_nanbox_f64(source_f64);
    let bag_keys = plain_bag_keys(source_f64);
    let from_bag = bag_keys.is_some();
    let (arr, n) = if let Some((keys, n)) = bag_keys {
        (keys.cast_const(), n)
    } else {
        let keys_arr = crate::proxy::js_reflect_own_keys(source_h.get_nanbox_f64());
        let keys_val = JSValue::from_bits(keys_arr.to_bits());
        if !keys_val.is_pointer() {
            return;
        }
        let arr = keys_val.as_pointer::<crate::array::ArrayHeader>();
        if arr.is_null() {
            return;
        }
        (arr, crate::array::js_array_length(arr))
    };
    // #7200: the widest window in the file. TWO trap invocations per key —
    // `getOwnPropertyDescriptor` and `get` — each arbitrary user code, with the
    // `ownKeys` result array and the target held across both and used after.
    let keys_h = scope.root_raw_const_ptr(arr);
    for i in 0..n {
        let arr = keys_h.get_raw_const_ptr::<crate::array::ArrayHeader>();
        let source_f64 = source_h.get_nanbox_f64();
        let key = if from_bag {
            super::ObjectKeys::new(arr.cast_mut(), n).get(i)
        } else {
            crate::array::js_array_get(arr, i)
        };
        if excluded.is_some_and(|excluded| rest_excludes(excluded, key)) {
            continue;
        }
        let iter_scope = crate::gc::RuntimeHandleScope::new();
        let key_h = iter_scope.root_nanbox_u64(key.bits());
        let key_f64 = f64::from_bits(key.bits());
        // Resolve the live descriptor without materializing ordinary property
        // facts. Proxy/exotic descriptors keep their public representation and
        // traps; the subsequent Get must still observe any intervening changes.
        // A bag that still holds plain data, with this key at its position,
        // answers both at once.
        let entry = from_bag
            .then(|| super::exotic_expando::exotic_expando_kind_of_value(source_f64))
            .flatten()
            .and_then(|(addr, _)| {
                let bag = super::exotic_expando::property_bag(addr);
                match positional_source_plan(bag) {
                    PositionalPlan::Keys(keys, count, hide) if (i as usize) < count => {
                        positional_entry(bag, keys, count, i as usize, hide)
                    }
                    _ => None,
                }
            })
            .filter(|(listed, _)| listed.bits() == key.bits());
        let value_f64 = if let Some((_, value)) = entry {
            value
        } else {
            if !own_property_is_enumerable(source_f64, key_f64) {
                continue;
            }
            // `[[Get]]` — fires the get trap.
            let key_f64 = f64::from_bits(key_h.get_nanbox_u64());
            let source_value = source_h.get_nanbox_f64();
            crate::proxy::js_reflect_get(source_value, key_f64, source_value)
        };
        let value_h = iter_scope.root_nanbox_f64(value_f64);
        let key_f64 = f64::from_bits(key_h.get_nanbox_u64());
        if key.is_any_string() {
            let key_ptr =
                crate::value::js_get_string_pointer_unified(key_f64) as *const crate::StringHeader;
            if !key_ptr.is_null() {
                object_assign_set_string_key(
                    define,
                    crate::value::js_nanbox_get_pointer(tgt_h.get_nanbox_f64())
                        as *mut ObjectHeader,
                    target_is_array,
                    key_ptr,
                    value_h.get_nanbox_f64(),
                );
            }
        } else if key.is_pointer() {
            let target_value = tgt_h.get_nanbox_f64();
            if define {
                crate::symbol::js_object_set_symbol_property(
                    target_value,
                    key_f64,
                    value_h.get_nanbox_f64(),
                );
            } else {
                crate::proxy::js_put_value_set(
                    target_value,
                    key_f64,
                    value_h.get_nanbox_f64(),
                    target_value,
                    1,
                );
            }
        }
    }
}

/// `Object.assign(target, source)` for a native handle, which has no heap
/// header: the source's own enumerable properties, each stored with [[Set]].
unsafe fn object_assign_to_handle(target_f64: f64, source_f64: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target_f64);
    let source = JSValue::from_bits(source_f64.to_bits());
    if source.is_undefined() || source.is_null() {
        return target_f64;
    }
    let source = scope.root_nanbox_f64(js_object_coerce(source_f64));
    let keys = crate::proxy::js_reflect_own_keys(source.get_nanbox_f64());
    let keys = scope.root_nanbox_f64(keys);
    let array =
        |keys: f64| JSValue::from_bits(keys.to_bits()).as_pointer::<crate::array::ArrayHeader>();
    for index in 0..crate::array::js_array_length(array(keys.get_nanbox_f64())) {
        let step = crate::gc::RuntimeHandleScope::new();
        let key = crate::array::js_array_get(array(keys.get_nanbox_f64()), index);
        let key = step.root_nanbox_u64(key.bits());
        if !own_property_is_enumerable(source.get_nanbox_f64(), key.get_nanbox_f64()) {
            continue;
        }
        let from = source.get_nanbox_f64();
        let value = crate::proxy::js_reflect_get(from, key.get_nanbox_f64(), from);
        let to = target.get_nanbox_f64();
        crate::proxy::js_put_value_set(to, key.get_nanbox_f64(), value, to, 1);
    }
    target.get_nanbox_f64()
}

/// Per spec, undefined/null target throws TypeError. Non-object sources
/// are skipped except string primitives, which expose enumerable index
/// properties (`Object.assign({}, "ab") -> {0:"a",1:"b"}`).
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_object_assign_one(target_f64: f64, source_f64: f64) -> f64 {
    #[cfg(perry_contract_checks)]
    let _writer = crate::contracts::RuntimeWriter::enter("Object.assign");
    if crate::builtin_write_guard::guards(target_f64) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let target = scope.root_nanbox_f64(target_f64);
        // The copy stores what was checked: the source's keys and values are
        // read once (`snapshot`), so no getter or proxy trap answers twice.
        let read = scope.root_nanbox_f64(crate::builtin_write_guard::snapshot(source_f64));
        crate::builtin_write_guard::check_copy(
            target.get_nanbox_f64(),
            read.get_nanbox_f64(),
            true,
        );
        return object_assign_one(target.get_nanbox_f64(), read.get_nanbox_f64(), false);
    }
    object_assign_one(target_f64, source_f64, false)
}

/// [`js_object_assign_one`] for a source literal whose keys the compiler read
/// (`Object.assign(Buffer, { from: f })`): the built-in-member guard does not
/// apply (`builtin_write_guard`).
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_object_assign_one_named(
    target_f64: f64,
    source_f64: f64,
) -> f64 {
    #[cfg(perry_contract_checks)]
    let _writer = crate::contracts::RuntimeWriter::enter("Object.assign");
    object_assign_one(target_f64, source_f64, false)
}

/// `Object.assign({}, source, ...)`'s first link, when the target is an empty
/// object literal written at the call. That object is created here, after
/// `source` was evaluated (creating `{}` first runs no code and is visible to
/// nothing), and is born with room for the own keys a plain data source's
/// shape lists, so the copy fills inline slots instead of spilling. Any other
/// source (a proxy, an array, a string, a primitive, an accessor or dictionary
/// object) gets the empty literal's own width. The copy is the unchanged
/// `Object.assign` of one source.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_object_assign_fresh(source_f64: f64) -> f64 {
    // With nothing in the way of a store, the copy is the copy of a spread.
    if !super::descriptor_state::object_proto_may_intercept_any()
        && super::spread::assigns_as_spread(source_f64)
    {
        let no_prefix = f64::from_bits(crate::value::TAG_UNDEFINED);
        return super::spread::js_object_spread_fresh_leading(no_prefix, source_f64, 0);
    }
    let width = super::spread::plain_data_key_count(source_f64);
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source_f64);
    let target = super::alloc_basic::object_alloc_plain(width);
    js_object_assign_one(
        crate::value::js_nanbox_pointer(target as i64),
        source.get_nanbox_f64(),
    )
}

/// `{ ...src }` inside a source-ordered object literal: CopyDataProperties
/// into the literal's own fresh object. The same enumeration of `src` as
/// `Object.assign`, but every property is DEFINED on the target
/// (`CreateDataPropertyOrThrow`), never assigned: an `Object.prototype`
/// accessor or read-only property of the same name neither runs nor rejects.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_object_literal_spread(target_f64: f64, source_f64: f64) -> f64 {
    object_assign_one(target_f64, source_f64, true)
}

/// `Object.assign(target, source)` for one source (`define == false`), or the
/// spread literal's CopyDataProperties (`define == true`).
unsafe fn object_assign_one(target_f64: f64, source_f64: f64, define: bool) -> f64 {
    let target_f64 = js_object_assign_validate_target(target_f64);

    // NOTE: a `process.env` target is handled in `object_assign_set_string_key`
    // (the single write funnel) rather than here. An early exit at this point
    // would have to re-implement source decoding, and the version that did got
    // all three edge cases wrong: it cast any source pointer to `ObjectHeader`
    // (type confusion on a string/array source) and it enumerated the source
    // with `js_object_keys_value`, which *throws* on `null`/`undefined` instead
    // of skipping it as the spec requires.
    let target_value = JSValue::from_bits(target_f64.to_bits());
    if !target_value.is_reference() {
        return target_f64;
    }
    // A proxy is no `ObjectHeader`, and a native handle (Blob, FormData,
    // Request, a Web Stream, an http.Agent, ...) is a registry id, not an
    // address: nothing below may read a header off either. Feed both to the
    // same descriptor-driven copy used whenever [[Set]] can run code, before
    // any heap admission. That funnel preserves source key order and target
    // set/define traps, and stores a handle's own property where `h.k = v`
    // stores it.
    if target_value.is_handle() || crate::proxy_hooks::proxy_is_proxy(target_f64) != 0 {
        let scope = crate::gc::RuntimeHandleScope::new();
        let target = scope.root_nanbox_f64(target_f64);
        let source = scope.root_nanbox_f64(source_f64);
        if !matches!(
            source.get_nanbox_u64(),
            crate::value::TAG_NULL | crate::value::TAG_UNDEFINED
        ) {
            let source = scope.root_nanbox_f64(js_object_coerce(source.get_nanbox_f64()));
            object_assign_enumerated_source(
                define,
                crate::value::js_nanbox_get_pointer(target.get_nanbox_f64()) as *mut ObjectHeader,
                false,
                source.get_nanbox_f64(),
            );
        }
        return target.get_nanbox_f64();
    }
    if target_value.is_handle() {
        return object_assign_to_handle(target_f64, source_f64);
    }
    let tgt_raw = target_value.as_pointer::<u8>() as usize;
    // A real `ObjectHeader` is heap-allocated and #[repr(C)] with u64 /
    // pointer fields, so a valid object pointer is always 8-byte aligned.
    // If a non-object target reaches here after nullish validation, skip
    // mutation rather than dereferencing an invalid pointer.
    if tgt_raw < 0x10000 || !tgt_raw.is_multiple_of(8) {
        return target_f64;
    }

    let target = tgt_raw as *mut ObjectHeader;

    // #2439: When the target is an array, an integer-keyed source property
    // (e.g. `Object.assign([1,2], {2:3})`) must grow the array's length, not
    // land as an inert object expando. `js_array_set_string_key` parses the
    // key as a canonical array index and routes through `js_array_set_f64_extend`
    // (which extends length + fills holes); non-numeric keys fall back to the
    // object-property path on the array's expando map. Detect array-ness once.
    let target_is_array = {
        let gc_header =
            (target as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        crate::gc_type_is_array!((*gc_header).obj_type)
    };

    let source = JSValue::from_bits(source_f64.to_bits());
    if source.is_undefined() || source.is_null() {
        return target_f64;
    }
    if source.is_any_string() {
        // #7200: the callee allocates per character, so the target it returns
        // through must be the post-collection one.
        let scope = crate::gc::RuntimeHandleScope::new();
        let tgt_h = scope.root_raw_mut_ptr(target);
        object_assign_string_source(define, target, target_is_array, source_f64);
        return tgt_h
            .with_mut_ptr::<ObjectHeader, _>(|t| crate::value::js_nanbox_pointer(t as i64));
    }

    // A Proxy source isn't an `ObjectHeader` (its NaN-box payload is a small
    // registry id, not a heap pointer), so the raw `keys_array` walk below
    // would skip it silently. Spec requires enumerating it through its traps —
    // `[[OwnPropertyKeys]]` (ownKeys), `[[GetOwnProperty]]`
    // (getOwnPropertyDescriptor) for the enumerable test, then `[[Get]]` for
    // each value — with every trap's abrupt completion propagating out (test262
    // Object/assign/source-own-prop-error + source-own-prop-keys-error).
    if crate::proxy_hooks::proxy_is_proxy(source_f64) != 0 {
        // #7200: every proxy trap is user code; the target can be anywhere by
        // the time the last one returns.
        let scope = crate::gc::RuntimeHandleScope::new();
        let tgt_h = scope.root_raw_mut_ptr(target);
        object_assign_enumerated_source(define, target, target_is_array, source_f64);
        return tgt_h
            .with_mut_ptr::<ObjectHeader, _>(|t| crate::value::js_nanbox_pointer(t as i64));
    }

    // A native handle's own properties live in its property bag, and a
    // `defineProperty` getter or an attribute can sit on any of them: the
    // descriptor-driven copy reads them all. A handle nothing was stored on
    // lists no own key and copies nothing (`{...new Blob([])}` is `{}`). The
    // exports of a deferred namespace are not in its slots either.
    if source.is_handle() || super::deferred_namespace::is_deferred(source_f64) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let tgt_h = scope.root_raw_mut_ptr(target);
        object_assign_enumerated_source(define, target, target_is_array, source_f64);
        return tgt_h
            .with_mut_ptr::<ObjectHeader, _>(|t| crate::value::js_nanbox_pointer(t as i64));
    }

    // Decode source pointer. Skip null/undefined/non-pointer sources.
    if !source.is_pointer() {
        return target_f64;
    }
    let src_raw = source.as_pointer::<u8>() as usize;
    // Same alignment guard as the target above — `src` is dereferenced at
    // `crate::object::object_keys_array(src)` just below; an unaligned non-object source must
    // be skipped, not dereferenced. Reject the WHOLE handle band, not just a
    // `< 0x10000` floor: a common-band registry id (crypto `Hash`, `Blob`, …)
    // can sit above 0x10000 and be 8-aligned, so the old floor let it through
    // and `crate::object::object_keys_array(src)` read unmapped memory (SIGSEGV). A native handle
    // has no own enumerable properties to spread, so skipping it yields `{}`,
    // matching Node (`{...new Blob([])}` === `{}`). node-suite/zlib/handle-band-object-ops
    // `{...blob}`/`{...hash}`.
    if !crate::value::addr_class::is_above_handle_band(src_raw)
        || !src_raw.is_multiple_of(8)
        || (crate::symbol::may_be_symbol_header(src_raw as *const u8)
            && crate::symbol::is_registered_symbol(src_raw))
    {
        return target_f64;
    }

    // The source is already a readable receiver at this boundary (the paths
    // below inspect its header and payload). Its own Symbol magic word rules
    // out ordinary objects before the allocator admission needed by Symbols.
    // A typed array of any kind, a Buffer, an ArrayBuffer and a DataView keep
    // their elements and named properties outside an ObjectHeader. Use the
    // descriptor-driven copy, including symbols and accessors, instead of
    // a second string-only loop with a raw source address across stores.
    if crate::buffer::header::is_owned_byte_cell(src_raw) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let target = scope.root_nanbox_f64(target_f64);
        object_assign_enumerated_source(
            define,
            crate::value::js_nanbox_get_pointer(target.get_nanbox_f64()) as *mut ObjectHeader,
            target_is_array,
            source_f64,
        );
        return target.get_nanbox_f64();
    }

    // A function, a Date, an Error, a Map, a Set, a Promise or a Temporal value
    // keeps its properties in a bag, not in an `ObjectHeader`. The
    // descriptor-driven copy lists them all in [[OwnPropertyKeys]] order,
    // symbols included, and skips a non-enumerable one, such as the `stack` of
    // an Error. Callable CommonJS exports (such as EventEmitter) can carry lazy
    // accessors: a raw data snapshot omits those exports and cannot observe a
    // getter deleting or redefining a later key.
    let exotic = super::exotic_expando::exotic_expando_kind(src_raw).is_some();
    if exotic || crate::closure::is_closure_ptr(src_raw) {
        if exotic && super::exotic_expando::property_bag(src_raw).is_null() {
            return target_f64;
        }
        // A definition runs no code of the program, so plain data is copied as
        // from an ordinary object.
        if define && let Some(bag) = plain_property_bag(source_f64) {
            return object_assign_one(target_f64, bag, define);
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let tgt_h = scope.root_raw_mut_ptr(target);
        object_assign_enumerated_source(define, target, target_is_array, source_f64);
        return tgt_h
            .with_mut_ptr::<ObjectHeader, _>(|t| crate::value::js_nanbox_pointer(t as i64));
    }

    let src = src_raw as *const ObjectHeader;

    // #6667: native-module namespace source (`Object.assign(t, require("crypto"))`).
    // Its exports resolve lazily through the vtable, so the raw keys_array walk
    // below sees only `__module__`. Enumerate + resolve the export surface, then
    // return — native-module namespaces carry no own symbol-keyed properties, so
    // the symbol-copy tail below would be a no-op.
    {
        let scope = crate::gc::RuntimeHandleScope::new();
        let tgt_h = scope.root_raw_mut_ptr(target);
        if super::native_module::copy_native_module_exports(
            src,
            |_| false,
            |key_ptr, value| {
                tgt_h.with_mut_ptr::<ObjectHeader, _>(|t| {
                    object_assign_set_string_key(define, t, target_is_array, key_ptr, value)
                });
            },
        ) {
            // `copy_native_module_exports` allocates (fresh export closures +
            // key strings); a minor GC there can evacuate `target`. Return the
            // handle-reloaded pointer so the caller threads the post-GC
            // location, not the stale `target_f64`.
            return tgt_h
                .with_mut_ptr::<ObjectHeader, _>(|t| crate::value::js_nanbox_pointer(t as i64));
        }
    }

    // An array source (`Object.assign(t, [1,2])`, `{ ...[1,2] }`) stores its
    // indexed elements in the `ArrayHeader` element buffer, NOT in an
    // `ObjectHeader.keys_array`. ArrayHeader has no such field, so the
    // keys_array read below would deref a garbage pointer and crash (the prior
    // behavior — a hard SIGSEGV on a common operation). Enumerate the dense
    // index range directly through the array API instead. (#5347 Object/assign)
    // Classify the source's GC type once. A genuine plain/class object keeps
    // its own string-keyed props in `ObjectHeader.keys_array`; an array keeps
    // indexed elements in its `ArrayHeader` buffer (handled below). Anything
    // else (Map/Set/Promise/Date/WeakMap/…) has its OWN header layout — reading
    // its bytes as `ObjectHeader.keys_array` yields a garbage pointer that the
    // key-copy loop then walks as an array (a memory-layout-dependent SIGBUS on
    // `Object.assign({}, new Map())`, #6070). Per CopyDataProperties such
    // exotics expose no own enumerable string keys through this path, so they
    // contribute nothing — skip them (mirrors `js_object_copy_own_fields`).
    // Probe the GcHeader without deref-faulting — a handle-band id that passed
    // the guards above would otherwise deref a non-heap address; mirrors the
    // sibling `js_object_copy_own_fields`.
    let source_obj_type = match crate::value::addr_class::try_read_gc_header(src_raw) {
        Some(h) => h.obj_type,
        None => return target_f64,
    };
    let source_is_array = crate::gc_type_is_array!(source_obj_type);

    // #7341: a RegExp source has no ObjectHeader keys array and must not enter
    // the plain-object copy arm. Its dedicated GC kind makes that decision
    // without reading any native payload word.
    //
    // Per CopyDataProperties a RegExp exposes no own enumerable string keys
    // through this path (`source`/`flags`/`lastIndex` are prototype accessors
    // or non-enumerable), so skipping contributes nothing and matches Node:
    // `Object.assign({}, /x/g)` is `{}`. Any own expandos a user attached live
    // in the exotic-expando side table, which this raw walk never read anyway.
    //
    // Repro: `Object.assign({}, /x/g)` under
    // PERRY_GC_PROTECT_FROMSPACE=1 PERRY_GC_HEAP_LIMIT=8.

    let positional_plan = if crate::gc_type_is_object!(source_obj_type) {
        positional_source_plan(src)
    } else {
        PositionalPlan::Refused
    };
    // An elements-backed source (an Array-subclass instance, an arguments
    // object) keeps its indices outside its keys: the ownKeys-driven copy
    // reads them, in order, with the rest.
    let elements_backed = crate::gc_type_is_object!(source_obj_type)
        && crate::array::subclass_elements::own_elements(src as usize).is_some();
    // The array copy below reads the slots, and a slot does not say whether its
    // element is enumerable. It also reads the named properties first, which a
    // getter among them would show.
    // A sparse array lists its keys instead of being walked up to its length.
    let array_with_attributes = source_is_array
        && (crate::array::array_is_sparse(src.cast())
            || super::owner_has_property_descriptors(src as usize)
            || crate::array::array_has_element_descriptors(src.cast())
            || (crate::array::array_has_named_layout(src.cast())
                && !super::accessor_descriptor_keys_for_obj(src as usize).is_empty()));
    let held = if define || elements_backed {
        None
    } else {
        positional_assign_target_is_safe(target, target_is_array, positional_plan)
    };
    let strict_set_is_shape_equivalent = held.is_some();
    if (!define
        || elements_backed
        || array_with_attributes
        || (crate::gc_type_is_object!(source_obj_type) && super::overflow::has_overflow(src)))
        && !strict_set_is_shape_equivalent
        && matches!(
            source_obj_type,
            crate::gc_object_type_pat!() | crate::gc_array_type_pat!()
        )
    {
        // Assign's [[Set]] can run a setter even for a plain data source, so
        // neither positional slots nor a prefiltered enumerable-key list stay
        // valid across stores. The descriptor-driven copy also snapshots the
        // symbol keys before any string-keyed setter can change the source.
        let scope = crate::gc::RuntimeHandleScope::new();
        let tgt_h = scope.root_raw_mut_ptr(target);
        object_assign_enumerated_source(define, target, target_is_array, source_f64);
        return tgt_h
            .with_mut_ptr::<ObjectHeader, _>(|t| crate::value::js_nanbox_pointer(t as i64));
    }

    // #7200: EVERYTHING BELOW RUNS WITH USER CODE IN THE WINDOW.
    //
    // Both copy loops reach a `[[Get]]` that short-circuits into
    // `invoke_accessor_getter` when the source carries an accessor descriptor —
    // i.e. they run ARBITRARY USER CODE inside this runtime helper. User code
    // reaches a loop back-edge poll, and under `PERRY_GC_MOVING_LOOP_POLLS=1`
    // that is an evacuating minor running with this Rust frame live.
    //
    // `target`, `src`, `src_keys`, `arr` and each `key_ptr` are raw addresses
    // in Rust locals. The collector rewrites ROOTS; a local is not one. Every
    // one of them is used *after* the getter returns — `target` and `key_ptr`
    // by the write funnel on the very next line, `src_keys`/`src`/`arr` by the
    // next iteration — so each is a from-space address for the rest of the
    // copy. That is the SIGSEGV in `{ ...src, tail: 7 }` with an accessor
    // source, and the silently-dropped value in its lighter variant.
    //
    // The function already models the fix one branch up: the native-module arm
    // opens a scope, roots `target`, and returns the handle-reloaded pointer.
    // This is that treatment applied to the arms the syntax actually takes, and
    // it spans BOTH numbered sections because the symbol tail's `[[Get]]` is a
    // symbol-keyed getter with exactly the same reach.
    let scope = crate::gc::RuntimeHandleScope::new();
    let tgt_h = scope.root_raw_mut_ptr(target);
    let src_h = scope.root_raw_const_ptr(src);
    let source_h = scope.root_nanbox_f64(source_f64);
    // [[OwnPropertyKeys]] is one snapshot taken before any copy: a source
    // whose shape proves it has no symbol key has none to copy, whatever a
    // getter or setter does to it later, and needs no symbol list.
    let source_has_no_symbols = super::spread::proves_no_symbols(source_f64);

    // 1) Copy own string-keyed enumerable properties from source to target,
    //    in source insertion order. Mirrors `js_object_copy_own_fields`.
    if source_is_array {
        let arr_h = scope.root_raw_const_ptr(src_raw as *const crate::array::ArrayHeader);
        let arr = arr_h.get_raw_const_ptr::<crate::array::ArrayHeader>();
        let n = crate::array::js_array_length(arr);
        // Snapshot string expandos (`arr.foo = …`, kept in the named-property
        // side table) BEFORE the index loop: that loop allocates, which can
        // trigger a GC that rekeys the side table to the moved array's new
        // address — after which a lookup by this (stale) address would miss
        // them. They sort AFTER the integer indices in [[OwnPropertyKeys]] order.
        let expandos: Vec<(String, f64)> =
            crate::array::array_named_property_enumeration_names(arr, true, n)
                .into_iter()
                .filter_map(|name| {
                    crate::array::array_named_property_get_by_name(arr, &name).map(|v| (name, v))
                })
                .collect();
        // A setter of the target can delete or replace a source property.
        let _expandos = crate::gc::PinnedValues::new(expandos.iter().map(|entry| entry.1));
        for i in 0..n {
            // Re-derive from the handle: `js_string_from_bytes` and the write
            // funnel both allocate, so the previous iteration may have moved the
            // source array and the target.
            let arr = arr_h.get_raw_const_ptr::<crate::array::ArrayHeader>();
            // Holes (absent indices) in a sparse array are NOT own enumerable
            // properties and must be skipped — Object.assign only copies own
            // enumerable properties (test262 assign/target-Array.js). An
            // index a prototype holds is not own either.
            if !crate::array::array_own_index_present(arr, i) {
                continue;
            }
            let value = crate::array::js_array_get(arr, i);
            let iter_scope = crate::gc::RuntimeHandleScope::new();
            let val_h = iter_scope.root_nanbox_u64(value.bits());
            let key = i.to_string();
            let key_ptr = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
            let key_h = iter_scope.root_string_ptr(key_ptr);
            tgt_h.with_mut_ptr::<ObjectHeader, _>(|t| {
                key_h.with_const_ptr::<crate::StringHeader, _>(|k| {
                    object_assign_set_string_key(
                        define,
                        t,
                        target_is_array,
                        k,
                        f64::from_bits(val_h.get_nanbox_u64()),
                    )
                })
            });
        }
        for (name, value) in expandos {
            let iter_scope = crate::gc::RuntimeHandleScope::new();
            let val_h = iter_scope.root_nanbox_f64(value);
            let key_ptr = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            let key_h = iter_scope.root_string_ptr(key_ptr);
            tgt_h.with_mut_ptr::<ObjectHeader, _>(|t| {
                key_h.with_const_ptr::<crate::StringHeader, _>(|k| {
                    object_assign_set_string_key(
                        define,
                        t,
                        target_is_array,
                        k,
                        val_h.get_nanbox_f64(),
                    )
                })
            });
        }
    } else if crate::gc_type_is_object!(source_obj_type)
        && copy_positional_source(
            define,
            positional_plan,
            held.unwrap_or(0),
            &tgt_h,
            &src_h,
            target_is_array,
        )
    {
        // Every own string key was an enumerable data property of the
        // source shape, copied by position (`copy_positional_source`).
    } else if crate::gc_type_is_object!(source_obj_type) {
        // Virtual reads decline the positional plan. Environment copies take
        // the descriptor-driven own-key snapshot, which refreshes their backing.
        if crate::process::is_process_env_object(source_h.get_nanbox_f64()) {
            object_assign_enumerated_source(
                define,
                tgt_h.get_raw_mut_ptr::<ObjectHeader>(),
                target_is_array,
                source_h.get_nanbox_f64(),
            );
            return tgt_h.with_mut_ptr::<ObjectHeader, _>(|target| {
                crate::value::js_nanbox_pointer(target as i64)
            });
        }
        let src_keys = if super::string_wrapper::length(src as usize).is_some() {
            let names = src_h.with_const_ptr(|src: *const ObjectHeader| {
                js_object_get_own_property_names(crate::value::js_nanbox_pointer(src as i64))
            });
            // A fresh result array: exclusively owned.
            crate::object::ObjectKeys::owned(
                crate::value::js_nanbox_get_pointer(names) as *mut crate::ArrayHeader
            )
        } else {
            crate::object::object_keys(src)
        };
        let keys_h = scope.root_raw_mut_ptr(src_keys.arr());
        if !src_keys.is_null() && (src_keys.arr() as usize) >= 0x10000 {
            // The receiver's count, snapshotted before any getter runs; the
            // view caps it at the array's capacity (a malformed keys array can
            // report a bogus, pointer-sized length, and an unclamped
            // `0..key_count` copy loop turns Object.assign / object spread into
            // a minutes-long spin).
            let key_count = (src_keys.count() as usize).min(
                crate::array::keys_array_len_capped_to_capacity(src_keys.arr()),
            );
            // The symbol keys belong to the same snapshot: a getter of the
            // string part may add one, which is not copied.
            let symbols = symbol_key_snapshot(&scope, &source_h, source_has_no_symbols);
            // Set once an own accessor's getter ran (string or symbol key):
            // from then on each later key is checked for own presence first,
            // since the getter may have deleted it (CopyDataProperties,
            // ECMA-262 7.3.25 step 4.c: the key's [[GetOwnProperty]] is read
            // before its value). Until a getter runs nothing can delete a key,
            // and nothing extra runs.
            let getter_ran =
                copy_string_keys(define, target_is_array, &tgt_h, &src_h, &keys_h, key_count);
            copy_symbol_keys(define, &tgt_h, &src_h, &source_h, symbols, getter_ran);
            return tgt_h
                .with_mut_ptr::<ObjectHeader, _>(|t| crate::value::js_nanbox_pointer(t as i64));
        }
    }

    // The string parts that reach here run no user code.
    let symbols = symbol_key_snapshot(&scope, &source_h, source_has_no_symbols);
    copy_symbol_keys(define, &tgt_h, &src_h, &source_h, symbols, false);

    // The target may have moved under any of the getters above; hand the caller
    // the post-collection address, not the `target_f64` captured on entry. The
    // native-module arm already does this; the main path did not, so `acc` in a
    // chained `Object.assign(t, a, b)` threaded a from-space pointer into the
    // next link.
    tgt_h.with_mut_ptr::<ObjectHeader, _>(|t| crate::value::js_nanbox_pointer(t as i64))
}

/// The source's own symbol keys, in `[[OwnPropertyKeys]]` symbol order: the
/// symbol part of CopyDataProperties' key list (ECMA-262 7.3.25 step 3).
/// Use the full own-symbol-key list — `clone_symbol_entries_for_obj_ptr` only
/// surfaces symbols with a stored *value*, missing accessor-only symbols
/// (`Object.defineProperty(o, sym, { get })`), so a symbol getter never
/// ran during assign (test262 assign/strings-and-symbol-order). The snapshot
/// is the fresh array of the symbols, rooted in `scope`: a getter can delete a
/// listed symbol and collect, and a symbol moves like any object. `None` when
/// the source has no symbol key.
///
/// # Safety
/// `source_h` roots a live source object.
pub(super) unsafe fn symbol_key_snapshot<'scope>(
    scope: &'scope crate::gc::RuntimeHandleScope,
    source_h: &crate::gc::RuntimeHandle<'_>,
    source_has_no_symbols: bool,
) -> Option<crate::gc::RuntimeHandle<'scope>> {
    if source_has_no_symbols {
        return None;
    }
    let symbols = crate::symbol::js_object_get_own_property_symbols(source_h.get_nanbox_f64())
        as *const crate::array::ArrayHeader;
    (!symbols.is_null() && crate::array::js_array_length(symbols) != 0)
        .then(|| scope.root_raw_const_ptr(symbols))
}

/// CopyDataProperties' symbol part (ECMA-262 7.3.25, `[[OwnPropertyKeys]]`
/// symbol order, after the string keys) from the source `source_h` (its raw
/// object `src_h`) onto the target `tgt_h`, over `symbols`, the source's
/// symbol keys as [`symbol_key_snapshot`] took them. `getter_ran`: a getter
/// already ran during the string part, so each symbol is re-checked for own
/// presence.
///
/// # Safety
/// The handles root a live target and source object.
pub(super) unsafe fn copy_symbol_keys(
    define: bool,
    tgt_h: &crate::gc::RuntimeHandle<'_>,
    src_h: &crate::gc::RuntimeHandle<'_>,
    source_h: &crate::gc::RuntimeHandle<'_>,
    symbols: Option<crate::gc::RuntimeHandle<'_>>,
    mut getter_ran: bool,
) {
    let Some(symbols_h) = symbols else {
        return;
    };
    let count =
        symbols_h.with_const_ptr::<crate::array::ArrayHeader, _>(crate::array::js_array_length);
    for i in 0..count {
        let sym = symbols_h
            .with_const_ptr::<crate::array::ArrayHeader, _>(|a| crate::array::js_array_get(a, i));
        let iter_scope = crate::gc::RuntimeHandleScope::new();
        let sym_h = iter_scope.root_nanbox_u64(sym.bits());
        if getter_ran
            && !crate::symbol::js_object_has_own_symbol(
                source_h.get_nanbox_f64(),
                sym_h.get_nanbox_f64(),
            )
        {
            continue;
        }
        // #7200: `js_object_get_symbol_property` below is a symbol-keyed
        // `[[Get]]` — an accessor there runs user code with the same reach as
        // the string-key loop's. `src_raw` keys the attribute side tables and
        // `target`/`target_f64` are the write destination, so all three are
        // re-derived from their handles each time round.
        let src_raw = src_h.get_raw_const_ptr::<ObjectHeader>() as usize;
        let sym_ptr = (sym_h.get_nanbox_u64() & crate::value::POINTER_MASK) as usize;
        if !crate::symbol::symbol_property_is_enumerable(src_raw, sym_ptr) {
            continue;
        }
        getter_ran |= crate::object::shaped_symbols::accessor(src_raw, sym_ptr).is_some();
        // Read the source value through `[[Get]]`, not the raw side-table bits,
        // so a symbol-keyed accessor's getter runs during `Object.assign`
        // (test262 assign/strings-and-symbol-order). The earlier string-key
        // copy already uses `[[Get]]` via `js_object_get_field_by_name`.
        let value_f64 = crate::symbol::js_object_get_symbol_property(
            source_h.get_nanbox_f64(),
            sym_h.get_nanbox_f64(),
        );
        let value_h = iter_scope.root_nanbox_f64(value_f64);
        let target_value =
            tgt_h.with_mut_ptr::<ObjectHeader, _>(|t| crate::value::js_nanbox_pointer(t as i64));
        if define {
            crate::symbol::js_object_set_symbol_property(
                target_value,
                sym_h.get_nanbox_f64(),
                value_h.get_nanbox_f64(),
            );
        } else {
            crate::proxy::js_put_value_set(
                target_value,
                sym_h.get_nanbox_f64(),
                value_h.get_nanbox_f64(),
                target_value,
                1,
            );
        }
    }
}

/// CopyDataProperties step 4 for one string key of an ordinary source, by
/// name: the key's own presence ([[GetOwnProperty]], step 4.c), its
/// enumerability, then `[[Get]]`. `None` when the key is skipped. The step a
/// spread source takes once a getter may have changed it (`copy_string_key`'s
/// re-check; `spread::accessor_spread` after its layout word moved).
///
/// # Safety
/// `src` is a live ordinary object; `key_bits` a string key. Runs user code.
pub(super) unsafe fn own_enumerable_value_by_name(
    src: *const ObjectHeader,
    key_bits: u64,
) -> Option<f64> {
    let key_f64 = f64::from_bits(key_bits);
    if crate::value::js_is_truthy(js_object_has_own(
        crate::value::js_nanbox_pointer(src as i64),
        key_f64,
    )) == 0
    {
        return None;
    }
    let mut sso_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    if let Some(name_bytes) =
        crate::string::js_string_key_bytes(JSValue::from_bits(key_bits), &mut sso_buf)
        && get_property_attrs_bytes(src as usize, name_bytes).is_some_and(|a| !a.enumerable())
    {
        return None;
    }
    let key_ptr =
        crate::value::js_get_string_pointer_unified(key_f64) as *const crate::StringHeader;
    if key_ptr.is_null() {
        return None;
    }
    Some(f64::from_bits(
        js_object_get_field_by_name(src, key_ptr).bits(),
    ))
}

/// How the target takes a copied key.
struct CopyTarget {
    define: bool,
    target_is_array: bool,
}

/// One own string key `i` of an ordinary-object spread/assign source:
/// CopyDataProperties (ECMA-262 7.3.25) step 4 for that key.
///
/// `RECHECK = false` is the plain loop's step: it returns `true`, without
/// reading the key, when the key is an own accessor, since its getter may
/// delete later keys. `RECHECK = true` (after such a key) first checks the
/// key's own presence ([[GetOwnProperty]], step 4.c), and always returns
/// `false`.
///
/// # Safety
/// The handles root a live target, source and source keys array.
#[inline(always)]
unsafe fn copy_string_key<const RECHECK: bool>(
    CopyTarget {
        define,
        target_is_array,
    }: CopyTarget,
    tgt_h: &crate::gc::RuntimeHandle<'_>,
    src_h: &crate::gc::RuntimeHandle<'_>,
    keys_h: &crate::gc::RuntimeHandle<'_>,
    hide_internal: bool,
    holey: bool,
    i: usize,
) -> bool {
    // Re-derive every raw address from its handle at the top of the
    // iteration: the PREVIOUS iteration's getter may have moved all
    // of them.
    let src_keys = keys_h.get_raw_mut_ptr::<crate::array::ArrayHeader>();
    let src = src_h.get_raw_const_ptr::<ObjectHeader>();
    let src_raw = src as usize;
    let key_val = crate::array::js_array_get(src_keys, i as u32);
    if !key_val.is_any_string() {
        return false;
    }
    // An optional key whose slot holds the hole is absent.
    if holey && crate::object::key_view::own_key_is_hole(src, key_val) {
        return false;
    }
    // One test of the key's entry covers both rare kinds: a private entry is
    // skipped; an accessor entry stops the plain loop before it is read.
    let entry = crate::object::key_attrs::keys_entry(src_keys, i as u32);
    if entry & (crate::object::key_attrs::ENTRY_PRIVATE | crate::object::key_attrs::ENTRY_ACCESSOR)
        != 0
    {
        if crate::object::key_attrs::entry_is_private(entry) {
            return false;
        }
        if !RECHECK {
            return true;
        }
    }
    if RECHECK
        && crate::value::js_is_truthy(js_object_has_own(
            crate::value::js_nanbox_pointer(src as i64),
            f64::from_bits(key_val.bits()),
        )) == 0
    {
        return false;
    }
    if hide_internal {
        let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        if crate::string::js_string_key_bytes(key_val, &mut buf)
            .is_some_and(crate::object::field_get_set::is_internal_runtime_key_bytes)
        {
            return false;
        }
    }
    let key_f64 = f64::from_bits(key_val.bits());
    let key_ptr =
        crate::value::js_get_string_pointer_unified(key_f64) as *const crate::StringHeader;
    if key_ptr.is_null() {
        return false;
    }
    let mut sso_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    if let Some(name_bytes) = crate::string::js_string_key_bytes(key_val, &mut sso_buf)
        && get_property_attrs_bytes(src_raw, name_bytes).is_some_and(|a| !a.enumerable())
    {
        return false;
    }
    // Per-iteration scope so the key/value roots are cut each time
    // round rather than growing the handle stack by 2 per key.
    let iter_scope = crate::gc::RuntimeHandleScope::new();
    let key_h = iter_scope.root_string_ptr(key_ptr);
    let field_f64 = f64::from_bits(js_object_get_field_by_name(src, key_ptr).bits());
    // The getter's RETURN VALUE is a fresh heap reference reachable
    // from nothing else, and the write funnel below allocates (key
    // interning, keys-array growth, shape transition). Root it and
    // read it back, exactly like the pointers.
    let val_h = iter_scope.root_nanbox_f64(field_f64);
    tgt_h.with_mut_ptr::<ObjectHeader, _>(|t| {
        key_h.with_const_ptr::<crate::StringHeader, _>(|k| {
            object_assign_set_string_key(define, t, target_is_array, k, val_h.get_nanbox_f64())
        })
    });
    false
}

/// The own string keys of an ordinary-object spread/assign source, in
/// [[OwnPropertyKeys]] order. Returns whether a getter ran. Out of line, since
/// `object_assign_one` copies most sources by position instead.
///
/// # Safety
/// As [`copy_string_key`]; the source keys array holds `key_count` keys.
#[inline(never)]
unsafe fn copy_string_keys(
    define: bool,
    target_is_array: bool,
    tgt_h: &crate::gc::RuntimeHandle<'_>,
    src_h: &crate::gc::RuntimeHandle<'_>,
    keys_h: &crate::gc::RuntimeHandle<'_>,
    key_count: usize,
) -> bool {
    // Use the public [[Get]] path, not raw field slots, so accessors run
    // and abrupt completions propagate the way Object.assign requires.
    // A class instance's runtime-internal keys are hidden by name. A
    // private entry (a class's `#x` field #11791, or a runtime
    // layout's internal slot) is never a property, so a lookup by
    // name cannot answer for it: the entry at the key's position in
    // the shape's own list does.
    let (hide_internal, holey, may_have_index) = src_h.with_const_ptr::<ObjectHeader, _>(|src| {
        (
            (*src).class_id != 0,
            crate::object::key_view::object_may_have_holes(src),
            super::shapes::object_shape_record(src)
                .is_none_or(|record| record.enum_bits() & super::key_attrs::ENUM_INDEX_KEY != 0),
        )
    });
    // The array indices come first, in ascending order: a getter, or a throw,
    // makes the order visible. The names of a boxed String are listed in that
    // order already.
    let order = if may_have_index {
        keys_h.with_mut_ptr::<crate::array::ArrayHeader, _>(|keys| {
            ecma_own_key_order(crate::object::ObjectKeys::new(keys, key_count as u32))
        })
    } else {
        None
    };
    let mut getter_ran = false;
    for at in 0..key_count {
        let i = order.as_ref().map_or(at, |order| order[at] as usize);
        // Until an own accessor is read no user code runs, so no key can be
        // deleted. From the first accessor key on, each is re-checked.
        getter_ran = getter_ran
            || copy_string_key::<false>(
                CopyTarget {
                    define,
                    target_is_array,
                },
                tgt_h,
                src_h,
                keys_h,
                hide_internal,
                holey,
                i,
            );
        if getter_ran {
            copy_string_key::<true>(
                CopyTarget {
                    define,
                    target_is_array,
                },
                tgt_h,
                src_h,
                keys_h,
                hide_internal,
                holey,
                i,
            );
        }
    }
    getter_ran
}

#[cfg(test)]
#[path = "assign_table_tests.rs"]
mod table_tests;

#[cfg(test)]
mod handle_tests {
    use crate::object::handle_expando::{handle_expando_get, test_support::TestSmallHandleOwner};

    unsafe extern "C" fn store(handle: i64, name: *const u8, len: usize, value: f64) {
        let name = std::str::from_utf8(std::slice::from_raw_parts(name, len)).unwrap();
        crate::object::handle_expando::handle_expando_set(handle, name, value);
    }

    unsafe extern "C" fn read(handle: i64, name: *const u8, len: usize) -> f64 {
        let name = std::str::from_utf8(std::slice::from_raw_parts(name, len)).unwrap();
        handle_expando_get(handle, name).unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED))
    }

    /// A handle id is not an address: one in the fetch band is 8-aligned and
    /// above 0x10000, so an address floor below the band's end reads a GC
    /// header at the id. The copy stores into the handle's property bag, and
    /// a handle source gives that bag's properties.
    #[test]
    fn assign_reads_and_writes_the_property_bag_of_a_handle() {
        let _lock = crate::gc::global_side_table_test_lock();
        let previous = crate::object::class_handles::swap_handle_property_set_dispatch_for_test(
            store as *mut (),
        );
        let previous_read =
            crate::object::class_handles::swap_handle_property_dispatch_for_test(read as *mut ());
        for id in [0x328i64, 0x40000, 0x100000] {
            let owner = TestSmallHandleOwner::new(id);
            let scope = crate::gc::RuntimeHandleScope::new();
            let source = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 1));
            let key = crate::string::js_string_from_bytes(b"extra".as_ptr(), 5);
            source.with_mut_ptr::<crate::object::ObjectHeader, _>(|o| {
                crate::object::js_object_set_field_by_name(o, key, 7.0)
            });
            let boxed = source.with_mut_ptr::<crate::object::ObjectHeader, _>(|o| {
                crate::value::js_nanbox_pointer(o as i64)
            });
            let result = unsafe { super::js_object_assign_one(owner.value(), boxed) };
            assert_eq!(result.to_bits(), owner.value().to_bits());
            // A Web Stream's store is the stdlib's own: here the copy only has
            // to leave the id alone.
            if crate::value::addr_class::is_stream_id_band(id as usize) {
                continue;
            }
            assert_eq!(handle_expando_get(id, "extra"), Some(7.0), "{id:#x}");

            let copy = unsafe { super::js_object_assign_fresh(owner.value()) };
            let key = crate::string::js_string_from_bytes(b"extra".as_ptr(), 5);
            let copied = crate::object::js_object_get_field_by_name_f64(
                crate::value::js_nanbox_get_pointer(copy) as *const crate::object::ObjectHeader,
                key,
            );
            assert_eq!(copied, 7.0, "{id:#x} as a source");
        }
        crate::object::class_handles::swap_handle_property_dispatch_for_test(previous_read);
        crate::object::class_handles::swap_handle_property_set_dispatch_for_test(previous);
    }
}

#[cfg(test)]
mod plain_bag_tests {
    use super::plain_bag_keys;
    use crate::object::exotic_expando::test_define_exotic_property;

    /// The bag of a Map, a Date or an Error with two added properties is copied
    /// from its key list. One with a symbol, an array index or a getter, and a
    /// value without a bag, takes [[OwnPropertyKeys]].
    #[test]
    fn a_bag_of_plain_data_is_its_own_key_list() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_gc = crate::gc::GcSuppressScope::new();
        let pointer = |addr: usize| crate::value::js_nanbox_pointer(addr as i64);
        let makes: [fn() -> f64; 3] = [
            || crate::value::js_nanbox_pointer(crate::map::js_map_alloc(0) as i64),
            || crate::date::js_date_new_from_timestamp(0.0),
            || crate::value::js_nanbox_pointer(crate::error::js_error_new() as i64),
        ];
        let count = |value: f64| unsafe { plain_bag_keys(value) }.map(|(_, count)| count);
        for make in makes {
            assert_eq!(count(make()), None);
            let with = |names: &[&str]| {
                let addr = crate::value::js_nanbox_get_pointer(make()) as usize;
                for name in names {
                    test_define_exotic_property(addr, name, 1.0f64.to_bits());
                }
                addr
            };
            assert_eq!(count(pointer(with(&["a", "b"]))), Some(2));
            assert_eq!(count(pointer(with(&["a", "1"]))), None);

            let symbol = pointer(with(&["a"]));
            unsafe {
                crate::symbol::js_object_set_symbol_property(
                    symbol,
                    pointer(crate::symbol::well_known_symbol("iterator") as usize),
                    1.0,
                );
            }
            assert_eq!(count(symbol), None);

            let getter = with(&["a"]);
            crate::object::descriptor_state::set_accessor_descriptor(
                getter,
                "g".to_string(),
                crate::object::descriptor_state::AccessorDescriptor {
                    get: crate::JSValue::pointer(0x1000 as *const u8).bits(),
                    set: 0,
                },
            );
            assert_eq!(count(pointer(getter)), None);
        }
    }
}
