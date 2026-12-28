//! The own-key stores a probe reads past an ordinary layout: an array's or a
//! function's named bag, the exotic receivers, and the overflow fallback.

use super::*;

#[path = "unborn.rs"]
mod unborn;
pub(super) use unborn::Past;
pub(super) use unborn::past_object_default;

#[cfg(test)]
#[path = "class_store_tests.rs"]
mod class_store_tests;

/// The own-key store [`super::bag_record_own`]'s one tail reads, once the
/// receiver kind named it: an array's named bag, or a function's store as
/// `closure::props::own_store_in` hands it over (also to [`exotic_get`]).
/// Only this module opens it.
#[derive(Clone, Copy)]
pub(crate) struct OwnStore(pub(super) *const ObjectHeader);

impl OwnStore {
    /// # Safety
    /// `store` is null (no store) or a live ordinary store object.
    #[inline(always)]
    pub(crate) unsafe fn new(store: *const ObjectHeader) -> Self {
        Self(store)
    }
}

/// The own key `key_bits` (hash `hash`) of function `closure`, read from its
/// bag by the ordinary own arm ([`super::bag_record_own`]), the arm an exotic receiver's
/// read takes first. A bag record whose probe word is not derived yet is
/// derived here, as [`probe_word`] does for any ordinary read.
///
/// # Safety
/// `closure` is a proven, live closure cell.
#[inline(never)]
pub(crate) unsafe fn closure_bag_own(
    closure: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> Result<f64, bool> {
    crate::closure::props::own_lookup(closure as usize, key_bits, hash)
}

/// Do the own keys of function `closure` provably lack `call`, `apply` and
/// `bind`? Answered by structure, never by a lookup: a function without a
/// store owns only its family's born keys, whose record carries the
/// publication-time absence fact; a function with a store owns its store
/// record's keys, whose record carries the same fact. `false` = not proven
/// (the caller asks the store).
///
/// # Safety
/// `closure` is a proven, live closure cell.
#[inline(always)]
pub(crate) unsafe fn closure_own_keys_lack_function_methods(
    closure: *const crate::closure::ClosureHeader,
) -> bool {
    let header = crate::gc::header_from_trusted_user_ptr(closure.cast());
    if (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        return false;
    }
    let bag = crate::closure::props::bag_of(closure as usize) as *const ObjectHeader;
    if bag.is_null() {
        if !crate::closure::shape::closure_on_plain_function_shape(closure) {
            // No store and no family keys: nothing is own (`bagless_own`).
            return true;
        }
        let r = family_record_of(super::super::ordinary_dir_addr(), (*closure).shape_id);
        return !r.is_null() && (*r).proves_no_function_method_keys();
    }
    let word = (*bag).parent_class_id;
    if word & crate::object::overflow::SHADOW_BIT != 0 {
        return false;
    }
    let r = record_of(super::super::ordinary_dir_addr(), LayoutWord(word));
    !r.is_null() && (*r).proves_no_function_method_keys()
}

/// A bag-less plain function's own key: its family record holds its own keys
/// (`length`, `name`; a constructor's `prototype` is not in it yet, and
/// nothing materialized it without a store). `Err(true)` for any other closure.
#[inline(always)]
pub(crate) unsafe fn bagless_own(
    closure: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> Result<f64, bool> {
    if crate::closure::shape::closure_on_plain_function_shape(closure) {
        let r = family_record_of(super::super::ordinary_dir_addr(), (*closure).shape_id);
        // No store holds nothing: a miss in the record is a miss in the store.
        return match family_position(r, key_bits, hash) {
            Ok((pos, load)) => Ok(family_hit(closure, r, pos, load)),
            Err(_) => Err(true),
        };
    }
    Err(true)
}

/// The own key of the ordinary store object `bag` (non-null), read through
/// its record in the ordinary directory, deriving a probe word not derived
/// yet, as [`probe_word`] does for any ordinary read. `None` when the
/// record cannot answer (shadowed, no record, probe not ready); `Some` the
/// record's answer.
#[inline(always)]
pub(crate) unsafe fn store_own_derived(
    bag: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> Option<Result<f64, bool>> {
    let word = (*bag).parent_class_id;
    if word & crate::object::overflow::SHADOW_BIT != 0 {
        return None;
    }
    let r = record_of(super::super::ordinary_dir_addr(), LayoutWord(word));
    if r.is_null() {
        return None;
    }
    let pw = probe_word(r);
    if pw & (PROBE_READY | PROBE_DECLINE | PROBE_CHECKED | PROBE_ATOMS) != PROBE_READY | PROBE_ATOMS
    {
        return None;
    }
    Some(list_position(r, pw, key_bits, hash).map(|(pos, load)| hit_value(bag, r, pos, load)))
}

#[inline(always)]
pub(super) unsafe fn exotic_get<const ABSENT: bool, const BAG: bool>(
    dir: *const u8,
    obj: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> f64 {
    let header = crate::gc::header_from_trusted_user_ptr(obj.cast());
    if (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        return hole();
    }
    let (named, proto, function) = match (*header).obj_type {
        crate::gc_array_type_pat!() => {
            // Array length is an intrinsic own property, stored in the array
            // header rather than its named bag. Never prove it absent by
            // walking the bag and prototypes (including for computed keys
            // read by a Proxy's get trap).
            if hash == crate::object::runtime_layouts::atom_hash(b"length") && {
                let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
                crate::string::js_string_key_bytes(
                    crate::JSValue::from_bits(key_bits),
                    &mut scratch,
                ) == Some(b"length".as_slice())
            } {
                return (*(obj as *const crate::array::ArrayHeader)).length as f64;
            }
            let named = (*(obj as *const crate::array::ArrayHeader)).named as *const ObjectHeader;
            if (*header)._reserved & crate::gc::GC_ARRAY_CUSTOM_PROTO != 0 {
                (named, None, false)
            } else {
                (
                    named,
                    Some(crate::closure::shape::INTRINSIC_SERIAL_ARRAY_PROTOTYPE),
                    false,
                )
            }
        }
        crate::gc::GC_TYPE_CLOSURE => {
            let c = obj as *const crate::closure::ClosureHeader;
            // A compiled body's function object on its family word: the
            // family record is its whole own shape, its identity the next
            // hop ([`family_get`]).
            if crate::closure::shape::closure_on_compiled_family(c) {
                if let Some(v) = family_get::<ABSENT>(dir, c, key_bits, hash) {
                    return v;
                }
            } else if crate::closure::shape::closure_on_bound_family(c) {
                // A bound function on its family word: the same record,
                // its `length` in its captures ([`bound_family_get`]).
                if let Some(v) = bound_family_get::<ABSENT>(dir, c, key_bits, hash) {
                    return v;
                }
            }
            let mut plain = crate::closure::shape::closure_on_plain_function_shape(c);
            // The function's own store, read first (`BAG`) by [`exotic_rest`]
            // as it reads an array's bag.
            let named = crate::closure::props::own_store_in(c as usize).0;
            if plain && named.is_null() {
                // A plain function without a store: its own keys are its
                // family record's ([`bagless_function_get`]).
                return bagless_function_get::<ABSENT>(dir, c, key_bits, hash);
            }
            // A plain or bound function's [[Prototype]] is its shape's
            // identity (`%Function.prototype%` until a link moves it).
            // A bound function's intrinsic `name` and `length` are its
            // target's, not static data of a body: those keys decline.
            let proto = if plain {
                crate::object::shapes::shape_proto_id((*c).shape_id)
            } else if dictionary_function_reads_through(c, hash) {
                Some(crate::closure::shape::INTRINSIC_SERIAL_FUNCTION)
            } else if !named.is_null() && async_or_generator_store_body(c) {
                // A compiled async or generator body with a store reads as
                // a plain one: its described shape names its kind's
                // prototype.
                plain = true;
                crate::object::shapes::shape_proto_id((*c).shape_id)
            } else {
                None
            };
            // A plain function with a bag asks its intrinsic keys after the
            // bag.
            (named, proto, plain)
        }
        _ => return hole(),
    };
    exotic_rest::<ABSENT, BAG>(dir, obj, named, proto, function, key_bits, hash)
}

/// A bag-less plain function's read: its family record is its first and
/// only own check and the slab row holding its [[Prototype]] identity
/// ([`family_own`]: a miss for any key but `length`, `name` and `prototype`
/// is one hash test), then the chain from that prototype.
#[inline(never)]
unsafe fn bagless_function_get<const ABSENT: bool>(
    dir: *const u8,
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> f64 {
    let family = family_record_of(dir, (*c).shape_id);
    if let Some(v) = family_own(family, c, key_bits, hash) {
        return v;
    }
    let proto = if !family.is_null() {
        Some((*family).proto_id)
    } else {
        crate::object::shapes::shape_proto_id((*c).shape_id)
    };
    exotic_rest::<ABSENT, false>(
        dir,
        c.cast(),
        std::ptr::null(),
        proto,
        false,
        key_bits,
        hash,
    )
}

/// The own key `key_bits` of the ordinary object `named`, which holds an
/// exotic receiver's own named properties: its value, or the hole for one the
/// probe does not read; `Err(true)` when it proves the key absent, `Err(false)`
/// when it cannot answer.
#[inline(always)]
pub(super) unsafe fn named_own(
    dir: *const u8,
    named: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> Result<f64, bool> {
    let word = (*named).parent_class_id;
    let r = record_of(dir, LayoutWord(word));
    if r.is_null() {
        return Err(false);
    }
    match own_position(r, key_bits, hash) {
        Ok(pos) => Ok(value_at(named, r, pos)),
        Err(true) if word & crate::object::overflow::SHADOW_BIT != 0 => {
            overflow_get(named, key_bits, hash).ok_or(true)
        }
        Err(absent) => Err(absent),
    }
}

/// [`exotic_get`] after the receiver's kind gave its bag `named`, its
/// [[Prototype]] identity `proto` and whether it is a plain `function` with
/// a bag: the bag's key (`BAG`), the function's intrinsic keys, the chain.
#[inline(always)]
unsafe fn exotic_rest<const ABSENT: bool, const BAG: bool>(
    dir: *const u8,
    obj: *const ObjectHeader,
    named: *const ObjectHeader,
    proto: Option<u64>,
    function: bool,
    key_bits: u64,
    hash: u64,
) -> f64 {
    let header = crate::gc::header_from_trusted_user_ptr(obj.cast());
    if BAG && !named.is_null() {
        match named_own(dir, named, key_bits, hash) {
            Ok(v) => return v,
            Err(true) => {}
            Err(false) => return hole(),
        }
    }
    // A bound function is asked only after its bag missed (an own key is
    // the common read).
    let proto = match proto {
        None if (*header).obj_type == crate::gc::GC_TYPE_CLOSURE
            && bound_on_described_shape(obj.cast(), hash) =>
        {
            crate::object::shapes::shape_proto_id(
                (*obj.cast::<crate::closure::ClosureHeader>()).shape_id,
            )
        }
        proto => proto,
    };
    let Some(serial) = proto else {
        return hole();
    };
    if function {
        // Not in the bag: the function layout's own keys.
        if let Some(v) = function_own_intrinsic(obj.cast(), key_bits, hash) {
            return v;
        }
    }
    let Some(p) = intrinsic_prototype(dir, serial) else {
        return unborn::read::<ABSENT>(dir, serial, key_bits, hash);
    };
    if serial == crate::closure::shape::INTRINSIC_SERIAL_ARRAY_PROTOTYPE {
        // `p` is `%Array.prototype%`'s holder; `%Array.prototype%` itself
        // (whose holder `named` is) continues at its own [[Prototype]]. A
        // write to the holder, or a relink of `%Array.prototype%`, sets the
        // holder's shadow bit.
        if p != named {
            let w = (*p).parent_class_id;
            let rn = record_of(dir, LayoutWord(w));
            if rn.is_null() || w & crate::object::overflow::SHADOW_BIT != 0 {
                return hole();
            }
            let pw = probe_word(rn);
            if pw & (PROBE_READY | PROBE_DECLINE | PROBE_ATOMS) != PROBE_READY | PROBE_ATOMS {
                return hole();
            }
            match list_position(rn, pw, key_bits, hash) {
                Ok((pos, load)) => return hit_value(p, rn, pos, load),
                Err(true) => {}
                Err(false) => return hole(),
            }
        }
        // `%Array.prototype%`'s [[Prototype]] is `%Object.prototype%`.
        return match object_prototype(dir) {
            Some(op) => exotic_chain::<ABSENT>(dir, op, key_bits, hash),
            None => hole(),
        };
    }
    exotic_chain::<ABSENT>(dir, p, key_bits, hash)
}

/// Is `c` a bound function on a described Function shape (its own keys are
/// its bag's, its [[Prototype]] its shape's identity), read for a key other
/// than the intrinsic `name`, `length` and `prototype`, which a bound
/// function answers from its target or not at all?
///
/// # Safety
/// `c` is a live closure cell.
#[inline(never)]
unsafe fn bound_on_described_shape(c: *const crate::closure::ClosureHeader, hash: u64) -> bool {
    use crate::object::runtime_layouts::atom_hash as h;
    const NAME: u64 = h(b"name");
    const LENGTH: u64 = h(b"length");
    const PROTOTYPE: u64 = h(b"prototype");
    let info = (*c).info;
    !info.is_null()
        && (*info).code == crate::closure::BOUND_FUNCTION_FUNC_PTR
        && (*c).shape_id != crate::closure::shape::function_dictionary_shape()
        && !matches!(hash, NAME | LENGTH | PROTOTYPE)
}

/// Does a read of `c` for the key hashed `hash`, once its bag proved the key
/// absent, continue at `%Function.prototype%`? True for a plain function body
/// on FunctionDictionary only because its bag holds an accessor
/// (`Array[Symbol.species]`): its own string keys, accessors included, are
/// its bag's, and with no internal state record it has no recorded
/// [[Prototype]] and no deleted marker. The synthesized intrinsic `name`,
/// `length` and `prototype`, and the perf_hooks `supportedEntryTypes`
/// static the complete read synthesizes, decline (#12720).
///
/// # Safety
/// `c` is a live closure cell.
#[inline(never)]
unsafe fn dictionary_function_reads_through(
    c: *const crate::closure::ClosureHeader,
    hash: u64,
) -> bool {
    use crate::object::runtime_layouts::atom_hash as h;
    const NAME: u64 = h(b"name");
    const LENGTH: u64 = h(b"length");
    const PROTOTYPE: u64 = h(b"prototype");
    const SUPPORTED_ENTRY_TYPES: u64 = h(b"supportedEntryTypes");
    let info = (*c).info;
    if info.is_null()
        || (*c).props.is_null()
        || (*c).shape_id != crate::closure::shape::function_dictionary_shape()
        || crate::closure::shape::is_class_info(info)
        || matches!(hash, NAME | LENGTH | PROTOTYPE | SUPPORTED_ENTRY_TYPES)
    {
        return false;
    }
    let code = (*info).code;
    code != crate::closure::BOUND_FUNCTION_FUNC_PTR
        && code != crate::closure::BOUND_METHOD_FUNC_PTR
        && (*info).flags
            & (crate::closure::FN_ASYNC
                | crate::closure::FN_GENERATOR
                | crate::closure::FN_ASYNC_GENERATOR)
            == 0
        && !crate::closure::props::has_state(c as usize)
}

/// [`chain_from`] from an exotic receiver's builtin prototype `next`: there
/// is no ordinary object to resume a complete walk from.
#[inline(never)]
unsafe fn exotic_chain<const ABSENT: bool>(
    dir: *const u8,
    next: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> f64 {
    chain_from::<ABSENT>(dir, std::ptr::null(), next, key_bits, hash)
}

/// A plain function's own intrinsic keys, which its layout lists before its
/// bag's (ECMA-262 §10.2.9 SetFunctionLength / §10.2.8 SetFunctionName,
/// §10.2.5 MakeConstructor): `length` and `name`, static data of its body,
/// and a constructor's `prototype`. `None` for any other key (it continues at
/// `%Function.prototype%`); otherwise the own value, or the hole marker when
/// the value is not static data: a name that is not an image string, or a
/// constructor's `prototype`, created on its first read. A bag entry (a
/// redefinition, a materialized `prototype`) was answered before this.
///
/// # Safety
/// `c` is a closure on a described Function shape of a plain body.
#[inline(always)]
unsafe fn function_own_intrinsic(
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> Option<f64> {
    use crate::object::runtime_layouts::atom_hash as h;
    const NAME: u64 = h(b"name");
    const LENGTH: u64 = h(b"length");
    const PROTOTYPE: u64 = h(b"prototype");
    if !matches!(hash, NAME | LENGTH | PROTOTYPE) {
        return None;
    }
    function_own_intrinsic_keyed(c, key_bits, hash)
}

/// A function object whose family record is its whole own shape: a
/// compiled body's ([`crate::closure::shape::closure_on_compiled_family`])
/// or a bound function's
/// ([`crate::closure::shape::closure_on_bound_family`]) on its family word,
/// its cell neither forwarded nor any other kind: the receiver of the
/// family presence arms.
///
/// # Safety
/// `obj` is a live heap payload above the handle floor.
#[inline(always)]
pub(super) unsafe fn own_family_closure(
    obj: *const ObjectHeader,
) -> Option<*const crate::closure::ClosureHeader> {
    if !crate::closure::shape::is_own_family_word((*obj).parent_class_id) {
        return None;
    }
    own_family_closure_on_word(obj)
}

/// [`own_family_closure`] for `obj` whose word the caller found to be an
/// own family word ([`crate::closure::shape::is_own_family_word`]).
///
/// # Safety
/// `obj` is a live heap payload above the handle floor, on an own family
/// word.
#[inline(always)]
unsafe fn own_family_closure_on_word(
    obj: *const ObjectHeader,
) -> Option<*const crate::closure::ClosureHeader> {
    debug_assert!(crate::closure::shape::is_own_family_word(
        (*obj).parent_class_id
    ));
    let header = crate::gc::header_from_trusted_user_ptr(obj.cast());
    if (*header).obj_type != crate::gc::GC_TYPE_CLOSURE
        || (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return None;
    }
    let c = obj as *const crate::closure::ClosureHeader;
    // On an own family word: a compiled body (its rows), or a bound row.
    (crate::closure::shape::compiled_body_on_family(c)
        || crate::closure::shape::closure_on_bound_family(c))
    .then_some(c)
}

/// The read of key `key_bits` (hash `hash`) of compiled family closure `c`
/// ([`compiled_family_closure`]): its family record is its whole own shape.
/// A listed key is `length` (the info's), `name` (its image string) or a
/// constructing family's `prototype` (its slot); any other key continues at
/// the record's [[Prototype]]. `None` when the record or the prototype
/// cannot say; the hole (the complete read answers) for a name that is no
/// image string, a `prototype` not made yet, a prototype the realm has not
/// named. The caller applies the verify hook, as for every exotic read.
#[inline(always)]
pub(super) unsafe fn family_get<const ABSENT: bool>(
    dir: *const u8,
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> Option<f64> {
    let r = family_record_of(dir, (*c).shape_id);
    let v = match family_position(r, key_bits, hash) {
        Ok((pos, _)) => compiled_family_value(c, pos),
        // Not named yet: no read here can continue on it (the complete
        // read answers).
        Err(true) => match intrinsic_prototype(dir, (*r).proto_id) {
            Some(p) => exotic_chain::<ABSENT>(dir, p, key_bits, hash),
            None => unborn::read::<ABSENT>(dir, (*r).proto_id, key_bits, hash),
        },
        Err(false) => return None,
    };
    Some(v)
}

/// The read of key `key_bits` (hash `hash`) of bound function `c` on its
/// family word ([`crate::closure::shape::closure_on_bound_family`]): the
/// record lists `length` (its captures', [`crate::closure::bound_length_of`])
/// and `name` (the hole: the complete read builds `"bound " + target name`
/// once, which moves the function off its family word); any other key
/// continues at the record's [[Prototype]]. `None` when the record cannot
/// say. Out of line and cold: the closure arm keeps the compiled-family
/// read's layout.
#[cold]
#[inline(never)]
unsafe fn bound_family_get<const ABSENT: bool>(
    dir: *const u8,
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> Option<f64> {
    let r = family_record_of(dir, (*c).shape_id);
    let v = match family_position(r, key_bits, hash) {
        Ok((pos, _)) if pos == crate::closure::shape::FAMILY_LENGTH_POS => {
            match crate::closure::bound_length_of(c) {
                Some(n) => n as f64,
                None => hole(),
            }
        }
        Ok(_) => hole(),
        Err(true) => match intrinsic_prototype(dir, (*r).proto_id) {
            Some(p) => exotic_chain::<ABSENT>(dir, p, key_bits, hash),
            None => unborn::read::<ABSENT>(dir, (*r).proto_id, key_bits, hash),
        },
        Err(false) => return None,
    };
    Some(v)
}

/// The value of position `pos` of compiled family closure `c`'s record:
/// `length` from its info alone (a compiled body has no builtin override),
/// `name` its image string, `prototype` its slot. The hole (the site's
/// slow operation answers) for a name that is no image string or a
/// `prototype` not made yet.
#[inline(always)]
unsafe fn compiled_family_value(c: *const crate::closure::ClosureHeader, pos: u32) -> f64 {
    let info = &*(*c).info;
    if pos == crate::closure::shape::FAMILY_LENGTH_POS {
        let n = crate::closure::info_length(info)
            .or_else(|| crate::closure::info_arity(info))
            .unwrap_or(0);
        return n as f64;
    }
    if pos == crate::closure::shape::FAMILY_PROTOTYPE_POS {
        return crate::closure::props::prototype_slot_value(c as usize).unwrap_or_else(hole);
    }
    match crate::builtins::function_name_image(info) {
        Some(s) => f64::from_bits(STRING_TAG | s as u64),
        // An anonymous body's `name` is the empty string (reflection's
        // precedence, as the keyed read's `info_value`).
        None if crate::builtins::function_name_is_empty(c) => {
            f64::from_bits(STRING_TAG | crate::object::runtime_layouts::empty_string_atom() as u64)
        }
        None => hole(),
    }
}

/// [`probe_has_walk`]'s arm for compiled family closure `c` (its record
/// `r`): `Ok(true)` key `key_bits` is an own key (a constructing family's
/// `prototype` too, made or not), `Ok(false)` it is none, `Err(())` the
/// record cannot say.
#[inline(always)]
pub(super) unsafe fn family_has_own(
    dir: *const u8,
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> Result<bool, ()> {
    match family_position(family_record_of(dir, (*c).shape_id), key_bits, hash) {
        Ok(_) => Ok(true),
        Err(true) => Ok(false),
        Err(false) => Err(()),
    }
}

/// The [[Prototype]] of compiled family closure `c`: its family record's
/// identity, the intrinsic the realm named for it (`None` before then).
#[inline(always)]
pub(super) unsafe fn family_prototype(
    dir: *const u8,
    c: *const crate::closure::ClosureHeader,
) -> Option<*const ObjectHeader> {
    let r = family_record_of(dir, (*c).shape_id);
    intrinsic_prototype(dir, (*r).proto_id)
}

/// [`family_prototype`] when the realm has not born the intrinsic its record
/// names ([`unborn::past_function_prototype`]): where the walk for key
/// `key_bits` (hash `hash`) continues.
#[inline(never)]
pub(super) unsafe fn family_past_unborn(
    dir: *const u8,
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> Option<unborn::Past> {
    let r = family_record_of(dir, (*c).shape_id);
    unborn::past_function_prototype(dir, (*r).proto_id, key_bits, hash)
}

/// Does the family `c` is born on list `prototype` (a constructing plain,
/// generator or async generator body; not an async one or a
/// non-constructor)?
///
/// # Safety
/// `c` is a live closure cell.
#[inline(always)]
unsafe fn base_lists_prototype(c: *const crate::closure::ClosureHeader) -> bool {
    let row = crate::closure::shape::closure_base_shape(c)
        .0
        .wrapping_sub(crate::codegen_abi::FUNCTION_LAYOUT_WORD);
    crate::closure::shape::family_lists_prototype(row)
}

/// Is `c` a compiled body's function object (any body kind; not a bound
/// one, not a class) on a described Function shape? Its store is born by
/// `closure::props` with the intrinsic `length` and `name` (a generator's
/// `prototype` too), the slot holds a constructing body's `prototype`, and
/// its shape names its [[Prototype]]: its kind's intrinsic, or a link.
///
/// # Safety
/// `c` is a live closure cell.
#[inline(always)]
unsafe fn compiled_store_body(c: *const crate::closure::ClosureHeader) -> bool {
    let info = (*c).info;
    !info.is_null()
        && (*info).flags & crate::codegen_abi::FN_COMPILED_BODY != 0
        && (*info).code != crate::closure::BOUND_FUNCTION_FUNC_PTR
        && (*info).code != crate::closure::BOUND_METHOD_FUNC_PTR
        && crate::closure::shape::closure_on_base_shape(c)
}

/// Is `c` a compiled async, generator or async generator body on a
/// described Function shape ([`compiled_store_body`])? The kind bits come
/// first: a class or a plain body leaves at one flag test.
///
/// # Safety
/// `c` is a live closure cell.
#[inline(always)]
unsafe fn async_or_generator_store_body(c: *const crate::closure::ClosureHeader) -> bool {
    let info = (*c).info;
    !info.is_null()
        && (*info).flags
            & (crate::closure::FN_ASYNC
                | crate::closure::FN_GENERATOR
                | crate::closure::FN_ASYNC_GENERATOR)
            != 0
        && compiled_store_body(c)
}

/// Can `obj`, a receiver with no ordinary record off a family word, be a
/// store closure ([`described_store_closure`], [`builtin_store_closure`],
/// [`class_store_closure`])? A closure with a body: the presence walk's only
/// test before its out-of-line arm.
///
/// # Safety
/// `obj` is a live heap payload above the handle floor.
#[inline(always)]
pub(super) unsafe fn maybe_store_closure(obj: *const ObjectHeader) -> bool {
    let header = crate::gc::header_from_trusted_user_ptr(obj.cast());
    if (*header).obj_type != crate::gc::GC_TYPE_CLOSURE {
        return false;
    }
    !(*(obj as *const crate::closure::ClosureHeader))
        .info
        .is_null()
}

/// `obj` as a compiled body's function object on a described Function shape
/// with a store ([`compiled_store_body`]), its cell not forwarded: the
/// receiver of the store presence arm.
///
/// # Safety
/// `obj` is a live heap payload above the handle floor.
#[inline(always)]
pub(super) unsafe fn described_store_closure(
    obj: *const ObjectHeader,
) -> Option<*const crate::closure::ClosureHeader> {
    let header = crate::gc::header_from_trusted_user_ptr(obj.cast());
    if (*header).obj_type != crate::gc::GC_TYPE_CLOSURE
        || (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return None;
    }
    let c = obj as *const crate::closure::ClosureHeader;
    (!crate::closure::props::own_store_in(c as usize).0.is_null() && compiled_store_body(c))
        .then_some(c)
}

/// [`probe_has_walk`]'s arm for store closure `c`
/// ([`described_store_closure`]): `Ok(true)` key `key_bits` is an own key
/// (a data entry of its store, or the `prototype` its slot holds, made or
/// not), `Ok(false)` it is none, `Err(())` the store cannot say (an
/// accessor or private entry, an overflow, no record, an intrinsic `name`
/// or `length` its store lacks).
///
/// # Safety
/// `c` is a store closure ([`described_store_closure`]).
#[inline(always)]
pub(super) unsafe fn store_has_own(
    dir: *const u8,
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> Result<bool, ()> {
    use crate::object::runtime_layouts::atom_hash as h;
    let bag = crate::closure::props::own_store_in(c as usize).0;
    let word = (*bag).parent_class_id;
    if word & crate::object::overflow::SHADOW_BIT != 0 {
        return Err(());
    }
    let r = record_of(dir, LayoutWord(word));
    if r.is_null() {
        return Err(());
    }
    match own_position(r, key_bits, hash) {
        // A hole here is an accessor, a private entry or an absent slot:
        // the complete operation tells them apart.
        Ok(pos) => {
            return if value_at(bag, r, pos).to_bits() == TAG_HOLE {
                Err(())
            } else {
                Ok(true)
            };
        }
        Err(true) => {}
        Err(false) => return Err(()),
    }
    if hash == h(b"name") || hash == h(b"length") {
        return Err(());
    }
    if hash != h(b"prototype") {
        return Ok(false);
    }
    if !crate::value::is_heap_string_bits(key_bits) {
        return Err(());
    }
    let key = (key_bits & POINTER_MASK) as *const crate::StringHeader;
    if (*key).byte_len != 9
        || std::slice::from_raw_parts(crate::string::string_data(key), 9) != b"prototype"
    {
        return Ok(false);
    }
    // Not in the store: a constructing family's slot holds it.
    Ok(base_lists_prototype(c) && !crate::closure::props::prototype_slot(c as usize).is_null())
}

/// Where the walk for key `key_bits` (hash `hash`) continues past store
/// closure `c` ([`described_store_closure`]): its shape's [[Prototype]]
/// identity once the realm named the intrinsic, past it by its declared
/// layout before then ([`unborn::past_function_prototype`]), else `None`
/// (a link to a program object, an identity that cannot say).
///
/// # Safety
/// `c` is a store closure.
#[inline(always)]
pub(super) unsafe fn store_next(
    dir: *const u8,
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> Option<unborn::Past> {
    let serial = crate::object::shapes::shape_proto_id((*c).shape_id)?;
    match intrinsic_prototype(dir, serial) {
        Some(p) => Some(unborn::Past::At(p)),
        None => unborn::past_function_prototype(dir, serial, key_bits, hash),
    }
}

/// `obj` as a built-in function object whose store is its whole own shape,
/// its cell not forwarded: the receiver of the built-in store presence arm.
/// A built-in function object (ECMA-262 clause 18, 10.3
/// CreateBuiltinFunction) is a runtime body: not compiled, bound or a class.
/// Its birth puts `length`, `name`, a constructor's `prototype` and its
/// statics in its store. On a described Function shape that shape names its
/// [[Prototype]]; on FunctionDictionary (an accessor or a symbol key in its
/// store, such as `[Symbol.species]`) without a state record it has no
/// recorded [[Prototype]] or delete marker, and its [[Prototype]] is its
/// base identity ([`builtin_next`]).
///
/// # Safety
/// `obj` is a live heap payload above the handle floor.
#[inline(always)]
pub(super) unsafe fn builtin_store_closure(
    obj: *const ObjectHeader,
) -> Option<*const crate::closure::ClosureHeader> {
    let header = crate::gc::header_from_trusted_user_ptr(obj.cast());
    if (*header).obj_type != crate::gc::GC_TYPE_CLOSURE
        || (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return None;
    }
    let c = obj as *const crate::closure::ClosureHeader;
    let info = (*c).info;
    (!info.is_null()
        && (*info).flags & crate::codegen_abi::FN_COMPILED_BODY == 0
        && (*info).code != crate::closure::BOUND_FUNCTION_FUNC_PTR
        && (*info).code != crate::closure::BOUND_METHOD_FUNC_PTR
        && !crate::closure::shape::is_class_info(info)
        && !crate::closure::props::own_store_in(c as usize).0.is_null()
        && ((*c).shape_id != crate::closure::shape::function_dictionary_shape()
            || !crate::closure::props::has_state(c as usize)))
    .then_some(c)
}

/// After [`store_has_own`] found key `hash` absent from built-in `c`'s
/// store ([`builtin_store_closure`]): is that key a `prototype` its store
/// alone cannot rule out? A built-in whose declaration cannot construct
/// (its base family lists no `prototype`) has none, and a built-in
/// constructor holds its `prototype` in its store; one born on a family
/// that lists it but whose store lacks it (the Proxy constructor, ECMA-262
/// 28.2; a host function the realm does not mark) is left to the complete
/// operation.
///
/// # Safety
/// `c` is a built-in store closure.
#[inline(always)]
pub(super) unsafe fn builtin_prototype_undecided(
    c: *const crate::closure::ClosureHeader,
    hash: u64,
) -> bool {
    hash == crate::object::runtime_layouts::atom_hash(b"prototype") && base_lists_prototype(c)
}

/// [`store_next`] for built-in store closure `c` ([`builtin_store_closure`]):
/// on FunctionDictionary its base identity (`%Function.prototype%`), else
/// its shape's.
///
/// # Safety
/// `c` is a built-in store closure.
#[inline(always)]
pub(super) unsafe fn builtin_next(
    dir: *const u8,
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> Option<unborn::Past> {
    let serial = if (*c).shape_id == crate::closure::shape::function_dictionary_shape() {
        crate::closure::shape::base_identity(c)
    } else {
        crate::object::shapes::shape_proto_id((*c).shape_id)?
    };
    match intrinsic_prototype(dir, serial) {
        Some(p) => Some(unborn::Past::At(p)),
        None => unborn::past_function_prototype(dir, serial, key_bits, hash),
    }
}

/// [`exotic_get`] for a receiver whose bag proved key `hash` absent: a
/// built-in function object ([`builtin_store_closure`]) holds every own key
/// in that bag, its store (ECMA-262 clause 18: `length`, `name`, a
/// constructor's `prototype`, its statics), so the read continues at its
/// [[Prototype]] ([`builtin_next`]), as the built-in walk of `in` does. A
/// `prototype` the store alone cannot rule out
/// ([`builtin_prototype_undecided`]) and every other receiver take the
/// complete exotic read.
///
/// # Safety
/// `obj` is a live heap payload above the handle floor whose bag missed.
#[cold]
#[inline(never)]
pub(super) unsafe fn builtin_get_past_store<const ABSENT: bool>(
    dir: *const u8,
    obj: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> f64 {
    let v = match builtin_store_closure(obj) {
        Some(c) if !builtin_prototype_undecided(c, hash) => {
            match builtin_next(dir, c, key_bits, hash) {
                Some(unborn::Past::At(p)) => exotic_chain::<ABSENT>(dir, p, key_bits, hash),
                Some(unborn::Past::End) => super::inherited::chain_absent::<ABSENT>(),
                None => hole(),
            }
        }
        _ => exotic_get::<ABSENT, false>(dir, obj, key_bits, hash),
    };
    if ABSENT {
        super::verify::answer(obj as usize, key_bits, v)
    } else {
        v
    }
}

/// `c`, a class function object (its info is the class constructor info),
/// as the receiver of the class store presence arm: a compiled class whose
/// mint finished. Its sticky class word says "ask the object", and the
/// object's own string keys are its store's (ECMA-262 15.7.14
/// ClassDefinitionEvaluation, 10.2.5 MakeConstructor): the mint
/// (`class_value_mint`) puts `length`, `name`, `prototype` and every
/// ClassBody static method and accessor in the store, a static field is a
/// store define, `defineProperty` a store edit and `delete` removes the
/// store key. A runtime-native class id (its statics may live in the native
/// tables) and a class during its mint (its parent link not resolved yet)
/// are left to the complete operation.
///
/// # Safety
/// `c` is a live closure cell whose info is the class constructor info.
#[inline(always)]
pub(super) unsafe fn class_store_closure(
    c: *const crate::closure::ClosureHeader,
) -> Option<*const crate::closure::ClosureHeader> {
    // Born old and pinned (`class_value_mint`): a class function object
    // never moves, so its cell is never a forwarding stub.
    debug_assert!(
        (*crate::gc::header_from_trusted_user_ptr(c.cast())).gc_flags
            & crate::gc::GC_FLAG_FORWARDED
            == 0
    );
    let id = crate::object::class_value::class_closure_id_unchecked(c)?;
    if id.wrapping_sub(1) >= crate::object::class_value::FIRST_RUNTIME_CLASS_ID - 1
        || class_parent_bits(c) == crate::value::TAG_UNDEFINED
        || crate::closure::props::own_store_in(c as usize).0.is_null()
    {
        return None;
    }
    Some(c)
}

/// Class function object `c`'s [[Prototype]]: its parent capture
/// (`class_value::constructor_parent_bits`, set at mint and by
/// `Object.setPrototypeOf`), `undefined` only while its mint runs.
#[inline(always)]
unsafe fn class_parent_bits(c: *const crate::closure::ClosureHeader) -> u64 {
    *crate::closure::closure_capture_slots_mut(c as *mut crate::closure::ClosureHeader)
        .add(crate::codegen_abi::CLASS_CONSTRUCTOR_PARENT_CAPTURE)
}

/// The class store presence arm for class function object `c`
/// ([`class_store_closure`]): `Ok(true)` string key `key_bits` is a data
/// entry of its store, `Ok(false)` its store lists no such key, `Err(())` the
/// store cannot say: a symbol key (a static symbol member lives in the class
/// symbol tables), a private entry, an overflow, no record, or a missing
/// `length` (a class whose length was never registered) or `prototype` (a
/// class whose prototype object was not born at its mint), which the
/// complete operation answers.
///
/// The shadow bit is the one test for a removed key: `delete` (its one
/// funnel, `closure::props::bag_remove_bytes`) of a present store key
/// establishes the store's overflow (`overflow::delete_untabled`), which
/// sets the bit for the store's life, and the key's fixed slot becomes the
/// hole there. An unshadowed class store is grown by key adds only (no
/// birth placeholders: it is no family object), so every key its record
/// lists holds a value.
///
/// # Safety
/// `c` is a class store closure ([`class_store_closure`]).
#[inline(always)]
pub(super) unsafe fn class_has_own(
    dir: *const u8,
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> Result<bool, ()> {
    use crate::object::runtime_layouts::atom_hash as h;
    if !crate::value::is_heap_string_bits(key_bits) {
        return Err(());
    }
    let bag = crate::closure::props::own_store_in(c as usize).0;
    let word = (*bag).parent_class_id;
    if word & crate::object::overflow::SHADOW_BIT != 0 {
        return Err(());
    }
    let r = record_of(dir, LayoutWord(word));
    if r.is_null() {
        return Err(());
    }
    match own_position(r, key_bits, hash) {
        Ok(pos) => {
            let keys = (*r).keys as usize as *const crate::array::ArrayHeader;
            let entry = crate::object::key_attrs::keys_entry(keys, pos);
            debug_assert!(value_at(bag, r, pos).to_bits() != TAG_HOLE);
            return if entry & crate::object::key_attrs::ENTRY_PRIVATE != 0 {
                Err(())
            } else {
                Ok(true)
            };
        }
        Err(true) => {}
        Err(false) => return Err(()),
    }
    if hash == h(b"length") || hash == h(b"prototype") {
        return Err(());
    }
    Ok(false)
}

/// Where the walk continues past class function object `c`
/// ([`class_store_closure`]): its [[Prototype]], the parent capture's
/// object (a parent class, a built-in constructor, `%Function.prototype%`,
/// any object `Object.setPrototypeOf` gave it); `null` ends the chain; a
/// word that names no heap object leaves it to the complete operation.
///
/// # Safety
/// `c` is a class store closure.
#[inline(always)]
pub(super) unsafe fn class_next(c: *const crate::closure::ClosureHeader) -> Option<unborn::Past> {
    let bits = class_parent_bits(c);
    if bits == crate::value::TAG_NULL {
        return Some(unborn::Past::End);
    }
    if bits & TAG_MASK != POINTER_TAG
        || ((bits & POINTER_MASK) as usize) < perry_abi::RECEIVER_HANDLE_FLOOR
    {
        return None;
    }
    Some(unborn::Past::At(
        (bits & POINTER_MASK) as *const ObjectHeader,
    ))
}

/// The family record of function layout word `word` (the rows below
/// `flat_base`, as `ShapeSlab::receiver_row_record_banded`), or null.
#[inline(always)]
pub(super) unsafe fn family_record_of(dir: *const u8, word: LayoutWord) -> *mut ShapeRecord {
    use crate::codegen_abi::{
        LAYOUT_BAND_SHIFT, LAYOUT_ROW_BITS_MASK, LAYOUT_SHADOW_BIT, LAYOUT_TAG,
    };
    let w = word.0 & !LAYOUT_SHADOW_BIT;
    if w.wrapping_sub(LAYOUT_TAG) >= 3 << LAYOUT_BAND_SHIFT {
        return std::ptr::null_mut();
    }
    // The row bits alone: the generation of a word is no part of its row.
    let row = (w.wrapping_add(crate::codegen_abi::LAYOUT_ROW_BIAS) & LAYOUT_ROW_BITS_MASK) as usize;
    let family = crate::codegen_abi::FUNCTION_FAMILY_ROWS as usize;
    if row >= family {
        return std::ptr::null_mut();
    }
    let base = *(dir.add(FLAT_BASE_OFFSET) as *const *mut ShapeRecord);
    base.wrapping_sub(family).wrapping_add(row)
}

/// The own key `key_bits` (hash `hash`) of bag-less plain function `c`
/// whose family record is `r` (null: not on a family word): the record's
/// INFO entries (`length`, `name`); a keyed record's miss proves the key
/// absent except a constructor's `prototype`.
#[inline(always)]
unsafe fn family_own(
    r: *mut ShapeRecord,
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> Option<f64> {
    use crate::object::runtime_layouts::atom_hash as h;
    const NAME: u64 = h(b"name");
    const LENGTH: u64 = h(b"length");
    const PROTOTYPE: u64 = h(b"prototype");
    // The record's keys are the INFO keys `length` and `name` and, for a
    // constructing family, `prototype`. Any other hash is no own key of a
    // bag-less function: the miss is this one test.
    if !matches!(hash, NAME | LENGTH | PROTOTYPE) {
        return None;
    }
    match family_position(r, key_bits, hash) {
        Ok((pos, load)) => Some(family_hit(c, r, pos, load)),
        // A keyed family record holds every own key of a bag-less
        // function: its miss proves the key is no own key (`prototype` of a
        // non-constructing family; a hash collision with `length`/`name`).
        Err(true) => None,
        Err(false) => function_own_intrinsic(c, key_bits, hash),
    }
}

/// [`computed::own_slot_holds`]'s [`computed::OwnSlot::NoRecord`] answered
/// for `obj`, whose word names no ordinary record and is an own family word:
/// a function object whose family record is its whole own shape
/// ([`own_family_closure`]) holds exactly the record's keys (`length`,
/// `name`, a constructing family's `prototype`, made or not), so a resolved
/// key `key` (an atom or symbol, hash `hash`) the list holds is present and
/// any other is absent ([`list_position`], the record's index). A GC leaf:
/// the record's probe word read as it is (never derived); a record not yet
/// derived, declined, checked or unkeyed is
/// [`computed::Presence::Unknown`], as is any other receiver on the word.
///
/// # Safety
/// `obj` is a live heap payload above the handle floor, on an own family
/// word; `dir` is this agent's shape directory or the empty one.
#[inline(always)]
pub(super) unsafe fn family_own_presence(
    dir: *const u8,
    obj: *const ObjectHeader,
    key: u64,
    hash: u64,
) -> super::computed::Presence {
    use super::computed::Presence;
    let Some(c) = own_family_closure_on_word(obj) else {
        return Presence::Unknown;
    };
    let r = family_record_of(dir, (*c).shape_id);
    if r.is_null() {
        return Presence::Unknown;
    }
    let probe = (*r).probe;
    if probe & (PROBE_READY | PROBE_ATOMS | PROBE_DECLINE | PROBE_CHECKED)
        != PROBE_READY | PROBE_ATOMS
        || (*r).logical_key_count == 0
    {
        return Presence::Unknown;
    }
    match family_list_position(r, probe, key, hash) {
        Some(_) => Presence::Present,
        None => Presence::Absent,
    }
}

/// The named read of key `key_bits` (hash `hash`) of bagless compiled-body
/// closure `c` (not forwarded): [`family_get`] out of line, one tail call
/// from the frame-free front (`bag_first_get`), so no other receiver
/// carries its frame. Its word is the authority: a bagless compiled body
/// sits on a compiled family row (its record) or, linked off it, on a
/// described word outside the family rows (no record: past the bag); the
/// dictionary row always has a bag, and bound and class cells carry no
/// compiled body. `prototype` is its slot (the hole: not
/// made yet, the site's slow operation makes it); `length` and `name` read
/// their info out of line ([`family_info_get`]); a key the record does not
/// list continues at the record's [[Prototype]] ([`family_chain_get`]); a
/// record not derived yet, declined or unkeyed leaves the read to the exotic continuation
/// (`array_named_get_past_bag`), as before. Each answer passes the verify
/// hook.
///
/// # Safety
/// `c` is a live, bagless compiled-body closure cell, not forwarded;
/// `dir` is this agent's shape directory.
#[inline(never)]
pub(super) unsafe fn family_leaf_get<const ABSENT: bool>(
    dir: *const u8,
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> f64 {
    let r = family_record_of(dir, (*c).shape_id);
    // The record's probe word as it is (never derived here): a record not
    // named, not derived yet, declined or unkeyed leaves the read to the
    // continuation.
    if r.is_null() {
        return super::array_named_get_past_bag::<ABSENT>(dir, c.cast(), key_bits, hash);
    }
    let probe = (*r).probe;
    if probe & (PROBE_READY | PROBE_ATOMS | PROBE_DECLINE) != PROBE_READY | PROBE_ATOMS
        || (*r).logical_key_count == 0
    {
        return super::array_named_get_past_bag::<ABSENT>(dir, c.cast(), key_bits, hash);
    }
    match family_list_position(r, probe, key_bits, hash) {
        Some(crate::closure::shape::FAMILY_PROTOTYPE_POS) => {
            family_prototype_get::<ABSENT>(c, key_bits)
        }
        Some(pos) => family_info_get::<ABSENT>(c, key_bits, pos),
        None => family_chain_get::<ABSENT>(dir, r, c, key_bits, hash),
    }
}

/// [`family_leaf_get`]'s `prototype`: its slot (the hole: not made yet, the
/// site's slow operation makes it). Out of line, so the leaf keeps no
/// frame: every arm of the leaf is a tail call.
#[inline(never)]
unsafe fn family_prototype_get<const ABSENT: bool>(
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
) -> f64 {
    let v = crate::closure::props::prototype_slot_value(c as usize).unwrap_or_else(hole);
    if ABSENT {
        verify::answer(c as usize, key_bits, v)
    } else {
        v
    }
}

/// [`family_leaf_get`]'s `length` or `name` (position `pos`): the info's
/// value ([`compiled_family_value`]).
#[cold]
#[inline(never)]
unsafe fn family_info_get<const ABSENT: bool>(
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    pos: u32,
) -> f64 {
    let v = compiled_family_value(c, pos);
    if ABSENT {
        verify::answer(c as usize, key_bits, v)
    } else {
        v
    }
}

/// [`family_leaf_get`] for a key family record `r` does not list: the read
/// continues at the record's [[Prototype]], born ([`exotic_chain`]) or not
/// yet ([`unborn::read`]), as [`family_get`]'s.
#[cold]
#[inline(never)]
unsafe fn family_chain_get<const ABSENT: bool>(
    dir: *const u8,
    r: *mut ShapeRecord,
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> f64 {
    let v = match intrinsic_prototype(dir, (*r).proto_id) {
        Some(p) => exotic_chain::<ABSENT>(dir, p, key_bits, hash),
        None => unborn::read::<ABSENT>(dir, (*r).proto_id, key_bits, hash),
    };
    if ABSENT {
        verify::answer(c as usize, key_bits, v)
    } else {
        v
    }
}

/// The position of own key `key_bits` (hash `hash`) in family record `r`
/// (null: not on a family word) of a bag-less plain function: `Ok((pos,
/// load))` an own key (its entry is an [`INFO_ENTRY`], [`family_hit`]),
/// `Err(true)` no own key (a keyed family record lists every own key of a
/// bag-less function, in their order), `Err(false)` the record cannot say.
/// The one reader of a family record's keys: reads ([`family_own`],
/// [`closure_bag_own`]) and presence ([`bagless_family_has_own`]).
#[inline(always)]
unsafe fn family_position(
    r: *mut ShapeRecord,
    key_bits: u64,
    hash: u64,
) -> Result<(u32, u32), bool> {
    if r.is_null() {
        return Err(false);
    }
    let pw = probe_word(r);
    if pw & (PROBE_READY | PROBE_DECLINE | PROBE_ATOMS) != PROBE_READY | PROBE_ATOMS {
        return Err(false);
    }
    // An unkeyed record (no key list) proves nothing.
    if (*r).logical_key_count == 0 {
        return Err(false);
    }
    match family_list_position(r, pw, key_bits, hash) {
        Some(pos) => Ok((pos, NO_LOAD)),
        None => Err(true),
    }
}

/// The position of key `key_bits` (hash `hash`) in keyed family record `r`
/// (`pw` its ready probe word with `PROBE_ATOMS`), or `None`: the key is no
/// own key. A function-layout record is always indexed and lists only
/// runtime atoms under their own words (`derive_word` asserts it), so an
/// entry is its position and the index word at that position is the key
/// (`derive_word` writes it): no text or alias arm and no read of the key
/// list, as [`list_position`] needs for an ordinary list.
///
/// # Safety
/// `r` is a function-layout record with `logical_key_count > 0` and `pw`
/// ready, atoms-only and not declined.
#[inline(always)]
pub(super) unsafe fn family_list_position(
    r: *const ShapeRecord,
    pw: u64,
    key_bits: u64,
    hash: u64,
) -> Option<u32> {
    let table = (pw & !PROBE_FLAGS) as *const KeyIndex;
    debug_assert!(!table.is_null() && (*r).object_kind().is_function_layout());
    let mask = (*table).mask as usize;
    let slots = KeyIndex::buckets(table);
    let mut b = hash as usize & mask;
    loop {
        let e = *slots.add(b);
        if e == u32::MAX {
            return None;
        }
        debug_assert!(e & (TEXT_ENTRY | ALIAS_ENTRY) == 0);
        let i = e & POS_BITS;
        if KeyIndex::word(table, i) == key_bits {
            return Some(i);
        }
        b = (b + 1) & mask;
    }
}

/// Is `key_bits` (hash `hash`) an own key of closure `c`, answered from its
/// family record: `Some(present)` for a bag-less plain function on a keyed
/// family record (`length`, `name` and, for a constructing family,
/// `prototype`, materialized or not), `None` when `c` has a bag or is not on
/// a family record (the caller's general presence check answers).
///
/// # Safety
/// `c` is a live closure cell.
pub(crate) unsafe fn bagless_family_has_own(
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> Option<bool> {
    if crate::closure::props::has_store(c as usize)
        || !crate::closure::shape::closure_on_plain_function_shape(c)
    {
        return None;
    }
    let header = crate::gc::header_from_trusted_user_ptr(c.cast());
    if (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        return None;
    }
    let r = family_record_of(super::super::ordinary_dir_addr(), (*c).shape_id);
    match family_position(r, key_bits, hash) {
        Ok(_) => Some(true),
        Err(true) => Some(false),
        Err(false) => None,
    }
}

#[inline(never)]
unsafe fn function_own_intrinsic_keyed(
    c: *const crate::closure::ClosureHeader,
    key_bits: u64,
    hash: u64,
) -> Option<f64> {
    use crate::object::runtime_layouts::atom_hash as h;
    let text: &[u8] = match hash {
        x if x == h(b"name") => b"name",
        x if x == h(b"length") => b"length",
        _ => b"prototype",
    };
    // A hash equal to an intrinsic's is that key only if the texts agree.
    if !crate::value::is_heap_string_bits(key_bits) {
        return Some(hole());
    }
    let key = (key_bits & POINTER_MASK) as *const crate::StringHeader;
    if (*key).byte_len as usize != text.len()
        || std::slice::from_raw_parts(crate::string::string_data(key), text.len()) != text
    {
        return None;
    }
    let info = (*c).info;
    Some(match text {
        b"length" => crate::closure::closure_length(c).unwrap_or(0) as f64,
        b"name" => match crate::builtins::function_name_image(info) {
            Some(s) => f64::from_bits(STRING_TAG | s as u64),
            None => hole(),
        },
        _ => {
            // Arrows, non-constructors and async bodies have no own
            // `prototype`; a generator owns one though it cannot construct,
            // also as a method (ECMA-262 15.5.4, 15.6.4) (#17242).
            let flags = (*info).flags;
            if flags & crate::closure::FN_GENERATOR != 0 && flags & crate::closure::FN_ARROW == 0 {
                return constructing_own_prototype(c);
            }
            let header = crate::gc::header_from_trusted_user_ptr(c.cast());
            if flags & (crate::closure::FN_ARROW | crate::closure::FN_NON_CONSTRUCTOR) != 0
                || (*header)._reserved & crate::gc::GC_CLOSURE_NON_CONSTRUCTABLE != 0
            {
                return None;
            }
            return constructing_own_prototype(c);
        }
    })
}

/// [`function_own_intrinsic_keyed`]'s `prototype` of constructor `c`, out
/// of line so the other keys keep their frame: none for a family that lists
/// no `prototype` (an async body); else, its bag having missed it, the
/// value its slot holds once made, or the hole (the complete read makes it).
///
/// # Safety
/// `c` is a live closure cell.
#[inline(never)]
unsafe fn constructing_own_prototype(c: *const crate::closure::ClosureHeader) -> Option<f64> {
    if !base_lists_prototype(c) {
        return None;
    }
    Some(crate::closure::props::prototype_slot_value(c as usize).unwrap_or_else(hole))
}

/// The builtin prototype object a reserved intrinsic `serial` names, read
/// from its identity word in the agent's word directory (the encoding of
/// runtime prototype families, `layout_desc::PerryProtoFamily`): `None`
/// before the realm named it.
#[inline(always)]
unsafe fn intrinsic_prototype(dir: *const u8, serial: u64) -> Option<*const ObjectHeader> {
    // A reserved intrinsic serial is an untagged 32-bit id: any other id
    // (a record's class or mixed identity) names no intrinsic, a decline.
    let serial = u32::try_from(serial).ok()?;
    let word_dir = *(dir.add(FLAT_BASE_OFFSET + 24) as *const *const u8);
    if word_dir.is_null() {
        return None;
    }
    let bits = *super::super::shapes_prototype::identity_word_slot_in(word_dir, serial as u64)?;
    if bits & TAG_MASK != POINTER_TAG
        || ((bits & POINTER_MASK) as usize) < perry_abi::RECEIVER_HANDLE_FLOOR
    {
        return None;
    }
    Some((bits & POINTER_MASK) as *const ObjectHeader)
}

/// The record's probe word is not derived yet, or declines.
#[cold]
#[inline(never)]
pub(super) unsafe fn probe_get_underived<const ABSENT: bool>(
    dir: *const u8,
    obj: *const ObjectHeader,
    word: LayoutWord,
    r: *mut ShapeRecord,
    key_bits: u64,
    hash: u64,
) -> f64 {
    // A host object answers its own reads: neither its list nor its overflow
    // (the own-key authority of a record moved to the NativeHost kind) is read
    // here; the hooked entry reaches the host. The shape kind decides, once.
    #[cfg(feature = "native-host-objects")]
    if (*r).kind_is(super::super::ShapeObjectKind::NativeHost) {
        return hole();
    }
    let v = match own_position(r, key_bits, hash) {
        Ok(pos) => own_value::<ABSENT>(dir, obj, r, pos, key_bits, hash),
        Err(proven) => {
            let probe = if proven { (*r).probe } else { 0 };
            probe_get_absent::<ABSENT>(dir, obj, word, r, probe, key_bits, hash)
        }
    };
    if ABSENT {
        verify::answer(obj as usize, key_bits, v)
    } else {
        v
    }
}

/// The receiver's layout does not hold the key: its overflow, then its
/// prototype chain. `probe` is the receiver's probe word when its list
/// proved the key absent (`PROBE_ATOMS`), else 0.
#[inline(always)]
unsafe fn probe_get_absent<const ABSENT: bool>(
    dir: *const u8,
    obj: *const ObjectHeader,
    word: LayoutWord,
    r: *mut ShapeRecord,
    probe: u64,
    key_bits: u64,
    hash: u64,
) -> f64 {
    // Every outcome is a tail call or a constant, so the caller's hit path
    // keeps its frameless form.
    if word.0 & crate::object::overflow::SHADOW_BIT != 0 {
        return overflow_then_inherited::<ABSENT>(dir, obj, r, probe, key_bits, hash);
    }
    if probe & PROBE_ATOMS == 0 {
        return hole();
    }
    inherited_get::<ABSENT>(dir, obj, r, key_bits, hash)
}

/// [`probe_get_absent`] for a receiver with an overflow.
#[inline(never)]
pub(super) unsafe fn overflow_then_inherited<const ABSENT: bool>(
    dir: *const u8,
    obj: *const ObjectHeader,
    r: *mut ShapeRecord,
    probe: u64,
    key_bits: u64,
    hash: u64,
) -> f64 {
    match overflow_get(obj, key_bits, hash) {
        Some(v) => v,
        None if probe & PROBE_ATOMS == 0 => hole(),
        None => inherited_get::<ABSENT>(dir, obj, r, key_bits, hash),
    }
}

/// The overflow entry for `key_bits`: `Some(value)` (for an accessor, its
/// [`pair_answer`]), `None` when the overflow proves the key absent.
/// Inlined at its callers as before the accessor arm existed: that arm is
/// one cold call.
#[inline(always)]
pub(super) unsafe fn overflow_get(
    obj: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> Option<f64> {
    // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    // A shadow bit with no overflow (an intrinsic prototype written in
    // place, a relink, a deleted shadow name): the layout's list is every
    // own key.
    if meta.is_null() || (*meta).overflow == 0 {
        return None;
    }
    let t = (*meta).overflow as usize as *const crate::object::overflow::Table;
    let i = crate::object::overflow::find_hashed(t, key_bits, hash)?;
    if *crate::object::overflow::attrs_at(t, i) as u8
        & crate::object::key_attrs::ENTRY_ACCESSOR_MASK
        != 0
    {
        return Some(overflow_accessor_answer(t, obj, i));
    }
    Some(
        crate::object::overflow::get_from_probe(t, obj, i)
            .map(f64::from_bits)
            .unwrap_or_else(hole),
    )
}
