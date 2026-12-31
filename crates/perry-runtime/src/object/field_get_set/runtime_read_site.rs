//! Runtime reads: a builtin's spec `Get(O, key)` on the one path.
//!
//! A builtin that reads a fixed key off a receiver it was handed (the promise
//! resolution's `Get(resolution, "then")`, the RegExp builtins' `Get(R,
//! "exec")` and flag reads, a stream's state fields) reads it exactly as an
//! emitted `o.key` site whose receiver no compile-time fact names: the
//! unknown-receiver probe (`layout_probe::perry_probe_get`) with the agent's
//! directory, and, when the probe declines, the cacheless complete read
//! (`js_object_get_field_slow`). Fixed-name Rust sites use `get_with_memo`:
//! the same leaf and collecting entrance as an emitted fixed-name read that
//! owns a shape/slot memo (`perry_probe_get_memo`, which asks the memo only
//! after an own miss, then `js_object_get_field_site_slow`). The memo retains
//! no heap addresses or getter values.
//!
//! # The key
//!
//! The probe compares key words: a property atom (one per text per agent) or
//! a symbol. A read looks its key's atom up per call (no allocation); a key
//! whose text has no atom yet cannot be a key of any list the probe answers
//! from, so the observable read mints it (an allocation, with the receiver
//! rooted) and the non-observable [`probe`] declines.
use crate::object::ObjectHeader;

/// A fixed key of a runtime read: a name or a symbol (its address).
#[derive(Clone, Copy)]
pub(crate) enum Key<'a> {
    Name(&'a [u8]),
    Symbol(usize),
}

/// What `Get(O, key)` would do, found without running anything.
#[derive(Clone, Copy)]
pub(crate) enum Answer {
    /// It returns this value (an own or inherited data property, or
    /// `undefined` for a proven absence).
    Data(u64),
    /// It calls this getter (NaN-boxed closure bits).
    Getter(u64),
}

/// The probe's key word and hash for `key`, when one exists without
/// allocating.
#[inline]
unsafe fn key_word(key: Key<'_>) -> Option<(u64, u64)> {
    match key {
        Key::Name(name) => {
            let hash = crate::object::key_bytes_hash(name.as_ptr(), name.len());
            let atom = crate::string::atom_lookup(name, hash)?;
            if !crate::string::is_property_atom(atom) {
                return None;
            }
            Some((
                crate::value::STRING_TAG | atom as u64,
                crate::string::property_atom_hash(atom),
            ))
        }
        Key::Symbol(symbol) => {
            if symbol == 0 {
                return None;
            }
            let bits = crate::value::POINTER_TAG | symbol as u64;
            if crate::symbol::js_is_symbol(f64::from_bits(bits)) == 0 {
                return None;
            }
            Some((bits, (*(symbol as *const crate::symbol::SymbolHeader)).id))
        }
    }
}

/// The accessor the read of `key_bits` on `obj` would call, by the layouts.
#[inline]
unsafe fn layout_accessor(
    obj: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> Option<crate::object::accessor_pair::Accessor> {
    use crate::object::layout_probe::lookup;
    lookup::accessor(
        obj,
        lookup::Key {
            bits: key_bits,
            hash,
        },
    )
}

/// The probe's answer for `key_bits` on `obj`, or `TAG_HOLE`.
#[inline(always)]
unsafe fn probe_word(obj: *const ObjectHeader, key_bits: u64, hash: u64) -> f64 {
    crate::object::layout_probe::perry_probe_get(
        crate::object::shapes::ordinary_dir_addr(),
        (obj as usize).wrapping_sub(perry_abi::RECEIVER_HANDLE_FLOOR) as i64,
        key_bits,
        hash,
    )
}

/// `Get(obj, key)` without running anything, when the receiver's layouts
/// answer it: a data value, or the getter it would call. `None` when only
/// the complete (observable) read can answer.
///
/// # Safety
/// `obj` is a live `GC_TYPE_OBJECT` above the handle band (see
/// [`object_receiver`]).
pub(crate) unsafe fn probe(obj: *const ObjectHeader, key: Key<'_>) -> Option<Answer> {
    let Some((key_bits, hash)) = key_word(key) else {
        return crate::object::method_site::read_holder::shape_answer(obj, key);
    };
    let v = probe_word(obj, key_bits, hash);
    if v.to_bits() != crate::value::TAG_HOLE {
        return Some(Answer::Data(v.to_bits()));
    }
    if let Some(acc) = layout_accessor(obj, key_bits, hash) {
        // A pair this word cannot read (`Accessor::default()`), a compiled
        // class getter or a setter-only pair: the observable read decides.
        if acc.raw_get != 0 || acc.static_get != 0 || acc.get == 0 {
            return None;
        }
        return Some(Answer::Getter(acc.get));
    }
    // A receiver or holder the probe declines (a builtin prototype): the
    // shapes' walk by key position.
    crate::object::method_site::read_holder::shape_answer(obj, key)
}

/// `Get(value, key)` for any `value` when its layouts answer it, as an
/// emitted `value[key]` site asks them: a data property's value, or
/// `undefined` for a proven absence. `None` when only the complete read can
/// answer (a getter to call, a proxy, a handle, a primitive). Runs and
/// allocates nothing.
///
/// # Safety
/// `value` is a live JS value.
pub(crate) unsafe fn layout_data(value: f64, key: Key<'_>) -> Option<f64> {
    let bits = value.to_bits();
    let payload = (bits & crate::value::POINTER_MASK) as usize;
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG
        || payload < perry_abi::RECEIVER_HANDLE_FLOOR
    {
        return None;
    }
    let (key_bits, hash) = key_word(key)?;
    let found = probe_word(payload as *const ObjectHeader, key_bits, hash);
    (found.to_bits() != crate::value::TAG_HOLE).then_some(found)
}

/// `OrdinaryGet(obj, key, receiver)` in one walk of `obj`'s layouts, for a
/// receiver that is not `obj` (a function whose [[Prototype]] is `obj`, such as
/// a callable class instance): a data property's value, `undefined` for a
/// proven absence, or the getter's result with `receiver` as `this` (a compiled
/// class getter or a getter closure). `None` when only the complete read can
/// answer (a key with no property atom, a chain or pair the layouts decline,
/// a static or setter-only pair); nothing has run then.
///
/// `name` is the key text; `key` is null or its header (`name`'s text). It
/// can run a getter, collect and throw.
///
/// # Safety
/// `obj` is a live `GC_TYPE_OBJECT` above the handle band (see
/// [`object_receiver`]); `key` is null or a live string header; `receiver` is
/// rooted by the caller.
pub(crate) unsafe fn get_with_receiver(
    obj: *const ObjectHeader,
    name: &[u8],
    key: *const crate::StringHeader,
    receiver: f64,
) -> Option<f64> {
    let atom = if key.is_null() {
        let hash = crate::object::key_bytes_hash(name.as_ptr(), name.len());
        crate::string::atom_lookup(name, hash).filter(|a| crate::string::is_property_atom(*a))?
    } else if crate::string::is_property_atom(key) {
        key
    } else {
        crate::string::existing_property_atom(key)?
    };
    let key_bits = crate::value::STRING_TAG | atom as u64;
    let hash = crate::string::property_atom_hash(atom);
    // One walk: a data value and a proven absence do not depend on the
    // receiver. What the lookup leaves to the complete read, the probe may
    // still answer.
    use crate::object::layout_probe::lookup::{self, Own};
    let found = lookup::find(
        obj,
        lookup::Key {
            bits: key_bits,
            hash,
        },
    );
    let acc = match found {
        Own::Value(v) => return Some(f64::from_bits(v)),
        Own::Absent => return Some(f64::from_bits(crate::value::TAG_UNDEFINED)),
        Own::Pair(pair) => crate::object::accessor_pair::pair_of_value(pair).unwrap_or_default(),
        Own::Other => {
            let v = probe_word(obj, key_bits, hash);
            return (v.to_bits() != crate::value::TAG_HOLE).then_some(v);
        }
    };
    if acc.static_get != 0 || (acc.raw_get == 0 && acc.get == 0) {
        // A static pair, a setter-only pair or one this word cannot read
        // (`Accessor::default()`): the complete read decides.
        return None;
    }
    // Nothing collected since the probe: `acc` names live getters.
    let (value, _) = crate::object::class_registry::invoke_instance_getter(acc, receiver);
    Some(f64::from_bits(value.bits()))
}

/// `Get(obj, key)`: the probe, else the complete read. It can run a getter,
/// collect and throw.
///
/// # Safety
/// As [`probe`]; `key` is the read's fixed key text.
pub(crate) unsafe fn get(obj: *mut ObjectHeader, key: &[u8]) -> f64 {
    get_with_memo(obj, key, std::ptr::null_mut())
}

/// Whether the layouts prove that neither the ordinary object `value` nor
/// anything on its chain has `name`: no setter and no read-only property can
/// answer a store of it. `false` when only the complete walk can tell. Runs
/// and allocates nothing.
///
/// # Safety
/// `value` is a live JS value.
pub(crate) unsafe fn proven_absent(value: f64, name: &[u8]) -> bool {
    use crate::object::layout_probe::lookup;
    let Some(obj) = object_receiver(value) else {
        return false;
    };
    let Some((bits, hash)) = key_word(Key::Name(name)) else {
        return false;
    };
    matches!(
        lookup::find(obj, lookup::Key { bits, hash }),
        lookup::Own::Absent
    )
}

/// [`get`] for a fixed-key Rust site that owns a shape/slot memo, read as an
/// emitted site that owns one: an own hit never reads the memo; an own miss
/// asks it; only the collecting entrance derives it.
///
/// # Safety
/// As [`get`]; `memo` is null or this site's shared atomic storage.
pub(crate) unsafe fn get_with_memo(
    obj: *mut ObjectHeader,
    key: &[u8],
    memo: *mut crate::object::layout_probe::site_memo::ReadSiteMemo,
) -> f64 {
    let hash = crate::object::key_bytes_hash(key.as_ptr(), key.len());
    let (atom, obj) = match crate::string::atom_lookup(key, hash) {
        Some(atom) if crate::string::is_property_atom(atom) => (atom, obj),
        _ => {
            // The first read per agent mints the atom: an allocation, so
            // the receiver is rooted across it.
            let scope = crate::gc::RuntimeHandleScope::new();
            let handle = scope.root_raw_mut_ptr(obj);
            handle.across_mut::<ObjectHeader, _>(|| {
                crate::string::js_string_pool_atom(key.as_ptr(), key.len() as u32, hash, 0)
                    as *const crate::StringHeader
            })
        }
    };
    let key_bits = crate::value::STRING_TAG | atom as u64;
    let hash = crate::string::property_atom_hash(atom);
    let v = if memo.is_null() {
        probe_word(obj, key_bits, hash)
    } else {
        crate::object::layout_probe::site_memo::perry_probe_get_memo(
            crate::object::shapes::ordinary_dir_addr(),
            (obj as usize).wrapping_sub(perry_abi::RECEIVER_HANDLE_FLOOR) as i64,
            key_bits,
            memo,
        )
    };
    if v.to_bits() != crate::value::TAG_HOLE {
        return v;
    }
    if memo.is_null() {
        super::js_object_get_field_slow(obj as i64, atom)
    } else {
        super::js_object_get_field_site_slow(obj as i64, atom, memo)
    }
}

/// [`get`] for a key already in hand as its property atom: the probe on the
/// key word, else the complete read. Nothing is looked up by text. It can
/// run a getter, collect and throw.
///
/// # Safety
/// As [`probe`]; `atom` is a live property atom.
pub(crate) unsafe fn get_atom(obj: *mut ObjectHeader, atom: *const crate::StringHeader) -> f64 {
    debug_assert!(crate::string::is_property_atom(atom));
    let key_bits = crate::value::STRING_TAG | atom as u64;
    let v = probe_word(obj, key_bits, crate::string::property_atom_hash(atom));
    if v.to_bits() != crate::value::TAG_HOLE {
        return v;
    }
    super::js_object_get_field_slow(obj as i64, atom)
}

/// The integer a Number property key names, when its canonical text is a
/// plain decimal integer: an INT32-tagged key, or an integral double of
/// magnitude at most 2^53 (`-0` names `"0"`). Every other Number keeps the
/// complete `ToPropertyKey` path.
#[inline]
pub(crate) fn integer_key(key: f64) -> Option<i64> {
    (key.is_finite() && key.fract() == 0.0 && key.abs() <= 9_007_199_254_740_992.0)
        .then_some(key as i64)
}

/// `ToString(n)` of an integer of magnitude at most 2^53, written into `buf`.
pub(crate) fn integer_key_text(n: i64, buf: &mut [u8; 24]) -> &[u8] {
    let mut i = buf.len();
    let mut m = n.unsigned_abs();
    loop {
        i -= 1;
        buf[i] = b'0' + (m % 10) as u8;
        m /= 10;
        if m == 0 {
            break;
        }
    }
    if n < 0 {
        i -= 1;
        buf[i] = b'-';
    }
    &buf[i..]
}

/// `Get(obj, n)` for a computed Number key `n` (see [`integer_key`]) by the
/// receiver's layouts: `arr[arr.length - 1]` on an empty array (`"-1"`),
/// `record[id]` on an ordinary object. The key's text is formed on the stack
/// and read by its atom exactly as an emitted `obj["-1"]` / `obj["7"]` site
/// reads it: an array-index text may be an element key, which no layout
/// lists, so it takes only an answer the probe finds
/// (`perry_probe_get_binding`), never absence; any other text takes the
/// probe's whole answer, absence included. A non-index text with no atom yet
/// mints it (the receiver rooted across the allocation), as [`get`] does; an
/// index text with no atom is in no list, so the complete read answers.
///
/// `Ok(value)`, or `Err(receiver)`, the receiver's current address, when only
/// the complete read can answer.
///
/// # Safety
/// `obj` is a live heap object above the handle band (an ordinary object or
/// an Array); the probe classifies it from its own header.
pub(crate) unsafe fn probe_integer_key(
    obj: *mut ObjectHeader,
    n: i64,
) -> Result<f64, *mut ObjectHeader> {
    let mut buf = [0u8; 24];
    let text = integer_key_text(n, &mut buf);
    let index = (0..i64::from(u32::MAX)).contains(&n);
    // An index key of an object with an elements store (an Array subclass
    // instance, a plain object's index store) lives in that store, which the
    // probe does not read: the complete read answers. Without a store, an
    // index key an object owns is a layout key (an Array subclass's
    // shape-carried elements included), which the probe reads as it is.
    if index {
        // A1_UNPROVEN: record-first: runtime read site (kind-A/B question for S0f).
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
        if !meta.is_null() && (*meta).elements != 0 {
            return Err(obj);
        }
    }
    let hash = crate::object::key_bytes_hash(text.as_ptr(), text.len());
    let (atom, obj) = match crate::string::atom_lookup(text, hash) {
        Some(atom) if crate::string::is_property_atom(atom) => (atom, obj),
        _ if index => return Err(obj),
        _ => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let handle = scope.root_raw_mut_ptr(obj);
            let atom = crate::string::js_string_pool_atom(text.as_ptr(), text.len() as u32, hash, 0)
                as *const crate::StringHeader;
            (
                atom,
                handle.with_mut_ptr::<ObjectHeader, _>(|handle_ptr| handle_ptr),
            )
        }
    };
    let key_bits = crate::value::STRING_TAG | atom as u64;
    let key_hash = crate::string::property_atom_hash(atom);
    let dir = crate::object::shapes::ordinary_dir_addr();
    let biased = (obj as usize).wrapping_sub(perry_abi::RECEIVER_HANDLE_FLOOR) as i64;
    let v = if index {
        crate::object::layout_probe::perry_probe_get_binding(dir, biased, key_bits, key_hash)
    } else {
        crate::object::layout_probe::perry_probe_get(dir, biased, key_bits, key_hash)
    };
    if v.to_bits() != crate::value::TAG_HOLE {
        Ok(v)
    } else {
        Err(obj)
    }
}

/// `obj[n] = value` for an integral Number key `key` that names an own plain
/// writable data property of the ordinary object `obj` (not an arguments
/// object, whose mapped indices alias its parameters): the probe store of the
/// key's atom, exactly the store the complete `[[Set]]` makes for an own
/// writable data property. `false` (nothing stored) for every other case,
/// a key add included: the complete `[[Set]]` then runs. GC leaf.
///
/// # Safety
/// `obj_bits` is any value bits.
pub(crate) unsafe fn store_integer_key(obj_bits: u64, key: f64, value: f64) -> bool {
    let Some(obj) = object_receiver(f64::from_bits(obj_bits)) else {
        return false;
    };
    if (*crate::gc::header_from_trusted_user_ptr(obj as *const u8))._reserved
        & crate::gc::OBJ_FLAG_ARGUMENTS
        != 0
    {
        return false;
    }
    // An element of a plain object's index store: its own data property.
    if crate::array::plain_elements::set_existing_number_key(obj, key, value) {
        return true;
    }
    let Some(n) = integer_key(key) else {
        return false;
    };
    if (0..i64::from(u32::MAX)).contains(&n) {
        // A1_UNPROVEN: record-first: runtime store site, as the read's index arm.
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
        let class_id = crate::object::class_registry::member_class_id((*obj).class_id);
        if (!meta.is_null() && (*meta).elements != 0)
            || (class_id != 0 && crate::array::is_array_subclass_class_id(class_id))
        {
            return false;
        }
    }
    let mut buf = [0u8; 24];
    let text = integer_key_text(n, &mut buf);
    let hash = crate::object::key_bytes_hash(text.as_ptr(), text.len());
    let Some(atom) = crate::string::atom_lookup(text, hash) else {
        return false;
    };
    if !crate::string::is_property_atom(atom) {
        return false;
    }
    crate::object::layout_probe::probe_set_existing(
        crate::object::shapes::ordinary_dir_addr(),
        crate::value::POINTER_TAG | obj as u64,
        crate::value::STRING_TAG | atom as u64,
        crate::string::property_atom_hash(atom),
        value,
    )
}

/// The ordinary-object receiver a read reads from: `value` is a pointer
/// above the handle band whose validated GC header says `GC_TYPE_OBJECT`.
/// Every other value (primitives, proxies and handles, arrays, closures,
/// promises, exotic cells) keeps its caller's generic `Get`.
#[inline]
pub(crate) fn object_receiver(value: f64) -> Option<*mut ObjectHeader> {
    let v = crate::value::JSValue::from_bits(value.to_bits());
    if !v.is_pointer() {
        return None;
    }
    let addr = (value.to_bits() & crate::value::POINTER_MASK) as usize;
    if !crate::value::addr_class::is_above_handle_band(addr) {
        return None;
    }
    let header = unsafe { crate::value::addr_class::try_read_gc_header(addr)? };
    (crate::gc_type_is_object!(header.obj_type)
        && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0)
        .then_some(addr as *mut ObjectHeader)
}

#[cfg(test)]
#[path = "runtime_read_site_tests.rs"]
mod tests;
