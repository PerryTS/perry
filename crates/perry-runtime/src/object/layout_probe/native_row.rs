//! Which member a call on an instance of a native class reaches: the class's
//! own, or one the program put in front of it.
use super::*;

/// Hops followed before the walk declines.
const HOPS: usize = 8;

/// The object `value` names, when it is one the probe may ask.
#[inline(always)]
fn object_of(value: f64) -> Option<*const ObjectHeader> {
    let bits = value.to_bits();
    let payload = (bits & POINTER_MASK) as usize;
    (bits & TAG_MASK == POINTER_TAG && payload >= perry_abi::RECEIVER_HANDLE_FLOOR)
        .then_some(payload as *const ObjectHeader)
}

/// The class id of the object `value` names, or 0.
#[inline(always)]
pub(crate) fn class_id(value: f64) -> u32 {
    // SAFETY: a value's payload above the handle band is a live heap object,
    // and every heap object starts with the word.
    object_of(value).map_or(0, |obj| unsafe { (*obj).class_id })
}

/// Is `key` proven to be no own property of `obj` (record `r`)?
#[inline(always)]
unsafe fn lacks_own(
    obj: *const ObjectHeader,
    r: *mut ShapeRecord,
    key_bits: u64,
    hash: u64,
) -> bool {
    if (*obj).parent_class_id & crate::object::overflow::SHADOW_BIT != 0 {
        // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
        if !meta.is_null() {
            let table = (*meta).overflow as usize as *const crate::object::overflow::Table;
            if !table.is_null() {
                return crate::object::overflow::find_hashed_with(table, key_bits, || hash)
                    .is_none();
            }
        }
    }
    match own_entry(r, key_bits, hash) {
        Err(absent) => absent,
        // A listed key whose slot is a hole is absent.
        Ok((pos, _)) => plain_data_at(r, pos) && value_at(obj, r, pos).to_bits() == TAG_HOLE,
    }
}

/// Does a call of the atom `key_bits` on `value` reach a prototype that
/// `is_native` accepts before any other object that has the key? The objects
/// in front answer by shape. GC leaf.
///
/// # Safety
/// `value` is a live value and `key_bits` a STRING-tagged property atom.
#[inline(never)]
pub(crate) unsafe fn reaches_native(
    value: f64,
    key_bits: u64,
    is_native: impl Fn(*const ObjectHeader) -> bool,
) -> bool {
    let Some(mut obj) = object_of(value) else {
        return false;
    };
    let dir = super::super::ordinary_dir_addr();
    let hash = site_key_hash::<true>(key_bits, 0);
    for _ in 0..HOPS {
        let r = record_of(dir, LayoutWord((*obj).parent_class_id));
        if r.is_null() || !(*r).present() || !lists_every_own_key(obj, r) {
            return false;
        }
        if !lacks_own(obj, r, key_bits, hash) {
            return false;
        }
        let super::inherited::Next::Object(next) = link_of(dir, obj, r) else {
            return false;
        };
        if is_native(next) {
            return true;
        }
        obj = next;
    }
    false
}

/// The native layout `proto` was born on: a write to a native prototype
/// leaves its word under the shadow bit.
///
/// # Safety
/// `proto` is a live object.
#[inline(always)]
pub(crate) unsafe fn birth_layout(proto: *const ObjectHeader) -> u32 {
    crate::object::layout_desc::layout_id_of_word((*proto).parent_class_id)
}

/// Are the record's list and the overflow every own key of `obj`? One compare
/// answers for a plain ordinary object.
#[inline(always)]
unsafe fn lists_every_own_key(obj: *const ObjectHeader, r: *const ShapeRecord) -> bool {
    #[cold]
    #[inline(never)]
    unsafe fn other(obj: *const ObjectHeader, r: *const ShapeRecord) -> bool {
        (*obj).class_id != crate::object::deferred_namespace::DEFERRED_NAMESPACE_CLASS_ID
            && super::inherited::walks_from(obj, r)
    }
    // [`link_of`] refuses an exotic read receiver, whatever its kind.
    ((*r).kind_is(super::super::ShapeObjectKind::Ordinary)
        && (*obj).class_id != crate::object::deferred_namespace::DEFERRED_NAMESPACE_CLASS_ID)
        || other(obj, r)
}

/// The value a read of the atom `key_bits` finds on `value`, or `TAG_HOLE`
/// when no shape proves one. GC leaf.
///
/// # Safety
/// As [`reaches_native`].
pub(crate) unsafe fn member_value(value: f64, key_bits: u64) -> f64 {
    perry_probe_get_value(
        super::super::ordinary_dir_addr(),
        value.to_bits(),
        key_bits,
        site_key_hash::<true>(key_bits, 0),
    )
}

/// The live `[[Prototype]]` of home object `home`, when the shapes name an
/// ordinary object there: where `super.key` starts. GC leaf.
///
/// # Safety
/// `home` is a live value.
pub(crate) unsafe fn super_base(home: f64) -> Option<*const ObjectHeader> {
    let obj = object_of(home)?;
    let dir = super::super::ordinary_dir_addr();
    let r = record_of(dir, LayoutWord((*obj).parent_class_id));
    if r.is_null() || !(*r).present() || !lists_every_own_key(obj, r) {
        return None;
    }
    match link_of(dir, obj, r) {
        super::inherited::Next::Object(base) => Some(base),
        _ => None,
    }
}
