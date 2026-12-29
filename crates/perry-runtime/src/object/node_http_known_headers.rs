//! `req.headers` for a list of field names met before. The requests of one
//! client name the same fields in the same order, so an object that was
//! filled field by field is kept as a pattern, with empty values: the next
//! request with these names gets a copy of it, by its layout, and the values
//! go to their slots.
//!
//! A client chooses the names, so there are few patterns, of limited size, and
//! a list of names becomes one when it comes for the second time.
use crate::JSValue;
use crate::array::ArrayHeader;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::value::{POINTER_MASK, SHORT_STRING_MAX_LEN};

const PATTERNS: usize = 8;
const MOST_FIELDS: u32 = 32;
const MOST_BYTES: usize = 1024;

struct Pattern {
    /// The names as they were sent, each behind its length in two bytes.
    names: Vec<u8>,
    fields: u32,
    object: f64,
}

struct Known {
    patterns: Vec<Pattern>,
    /// The place the next pattern takes.
    next: usize,
    /// Hashes of the lists that came once.
    once: [u64; PATTERNS],
    next_once: usize,
}

crate::perry_thread_local! {
    static KNOWN: std::cell::RefCell<Known> = const {
        std::cell::RefCell::new(Known {
            patterns: Vec::new(),
            next: 0,
            once: [0; PATTERNS],
            next_once: 0,
        })
    };
}

fn scan(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    KNOWN.with(|known| {
        for pattern in &mut known.borrow_mut().patterns {
            visitor.visit_nanbox_f64_slot(&mut pattern.object);
        }
    });
}

/// `{}`: an ordinary object from its birth, which its shape shows once the
/// fields are in it.
pub(super) fn empty() -> f64 {
    crate::value::js_nanbox_pointer(super::js_object_alloc_plain(0) as i64)
}

/// The array behind `raw` when it holds `fields` names and values and nothing
/// but its own slots answers for an element.
fn lines(raw: f64, fields: u32) -> Option<*const ArrayHeader> {
    let bits = raw.to_bits();
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return None;
    }
    let address = (bits & POINTER_MASK) as usize;
    // SAFETY: the address of a live value.
    let header = unsafe { crate::value::addr_class::try_read_gc_header(address) }?;
    if crate::gc_type_is_not_array!(header.obj_type) {
        return None;
    }
    let array = address as *const ArrayHeader;
    (crate::array::js_array_length(array) >= fields * 2
        && !crate::array::array_has_element_descriptors(array))
    .then_some(array)
}

fn element(array: *const ArrayHeader, at: u32) -> JSValue {
    JSValue::from_bits(crate::array::js_array_get_f64(array, at).to_bits())
}

/// Whether `names` is the list of the names in `array`.
///
/// # Safety
/// `array` is what [`lines`] returned, and nothing was allocated since.
unsafe fn same_names(array: *const ArrayHeader, fields: u32, names: &[u8]) -> bool {
    let mut rest = names;
    (0..fields).all(|field| {
        let mut scratch = [0; SHORT_STRING_MAX_LEN];
        // SAFETY: a value of the live array.
        let name =
            unsafe { crate::string::js_string_key_bytes(element(array, field * 2), &mut scratch) };
        let Some(name) = name else { return false };
        let Some((length, after)) = rest.split_first_chunk::<2>() else {
            return false;
        };
        let length = u16::from_le_bytes(*length) as usize;
        if length != name.len() || after.get(..length) != Some(name) {
            return false;
        }
        rest = &after[length..];
        true
    })
}

/// The headers object of a request whose first `count` values of `rawHeaders`
/// are `raw`'s, when its names are a pattern. The caller has shown that the
/// request's `_addHeaderLine` is the runtime's.
pub(super) fn made(raw: &RuntimeHandle<'_>, count: f64) -> Option<f64> {
    let fields = field_count(count)?;
    let array = lines(raw.get_nanbox_f64(), fields)?;
    let pattern = KNOWN.with(|known| {
        known
            .borrow()
            .patterns
            .iter()
            // SAFETY: the live array; a comparison allocates nothing.
            .find(|p| p.fields == fields && unsafe { same_names(array, fields, &p.names) })
            .map(|p| p.object)
    })?;
    if (0..fields).any(|field| !element(array, field * 2 + 1).is_any_string())
        // A field that the pattern's object lacks may be a setter's.
        || super::descriptor_state::object_proto_may_intercept_any()
    {
        return None;
    }
    // SAFETY: a live plain object of the pattern's layout, which has a slot
    // for each field; the values are read again after the copy was allocated.
    unsafe {
        let copy = super::assign::js_object_assign_fresh(pattern);
        let object = (copy.to_bits() & POINTER_MASK) as *mut super::ObjectHeader;
        let array = (raw.get_nanbox_u64() & POINTER_MASK) as *const ArrayHeader;
        for field in 0..fields {
            super::js_object_set_field(object, field, element(array, field * 2 + 1));
        }
        Some(copy)
    }
}

fn field_count(count: f64) -> Option<u32> {
    let fields = count / 2.0;
    (fields >= 1.0 && fields <= f64::from(MOST_FIELDS) && fields.fract() == 0.0)
        .then_some(fields as u32)
}

/// Keep `object`, which `_addHeaderLine` has just filled from `raw`, as a
/// pattern when its names came before.
pub(super) fn learn(raw: &RuntimeHandle<'_>, count: f64, object: f64) {
    let Some(fields) = field_count(count) else {
        return;
    };
    // SAFETY: a live value; one field for each name, in the order they came,
    // is what the copy relies on.
    if unsafe { super::spread::plain_data_len(object) } != Some(fields) {
        return;
    }
    let Some(names) = names_of_slots(raw.get_nanbox_f64(), fields, object) else {
        return;
    };
    let hash = crate::json::shape_hash(&names);
    let second = KNOWN.with(|known| {
        let known = &mut *known.borrow_mut();
        let second = known.once.contains(&hash);
        if !second {
            known.once[known.next_once] = hash;
            known.next_once = (known.next_once + 1) % PATTERNS;
        }
        second
    });
    if !second {
        return;
    }
    crate::gc::gc_register_mutable_root_scanner_named_once("node_http_known_headers", scan);
    let scope = RuntimeHandleScope::new();
    // SAFETY: a live plain object; its copy is plain and holds no slot the
    // original lacks.
    let copy = scope.root_nanbox_f64(unsafe { super::assign::js_object_assign_fresh(object) });
    let empty = JSValue::short_string_unchecked(b"");
    for field in 0..fields {
        let object = (copy.get_nanbox_u64() & POINTER_MASK) as *mut super::ObjectHeader;
        super::js_object_set_field(object, field, empty);
    }
    let object = copy.get_nanbox_f64();
    // SAFETY: as above.
    if unsafe { super::spread::plain_data_len(object) } != Some(fields) {
        return;
    }
    KNOWN.with(|known| {
        let known = &mut *known.borrow_mut();
        let pattern = Pattern {
            names,
            fields,
            object,
        };
        let at = known.next;
        known.next = (at + 1) % PATTERNS;
        match known.patterns.get_mut(at) {
            Some(old) => *old = pattern,
            None => known.patterns.push(pattern),
        }
    });
}

/// The names in `raw`, as [`Pattern::names`] holds them, when field `n` of
/// `object` is the `n`th of them, in slot `n`.
fn names_of_slots(raw: f64, fields: u32, object: f64) -> Option<Vec<u8>> {
    let array = lines(raw, fields)?;
    let header = (object.to_bits() & POINTER_MASK) as *const super::ObjectHeader;
    let mut names = Vec::new();
    for field in 0..fields {
        let (mut a, mut b) = ([0; SHORT_STRING_MAX_LEN], [0; SHORT_STRING_MAX_LEN]);
        // SAFETY: live values; nothing here allocates on the JS heap.
        unsafe {
            let (key, value) = super::spread::plain_data_entry(object, field)?;
            let name = crate::string::js_string_key_bytes(element(array, field * 2), &mut a)?;
            let key = crate::string::js_string_key_bytes(JSValue::from_bits(key), &mut b)?;
            if !name.eq_ignore_ascii_case(key)
                || !JSValue::from_bits(value).is_any_string()
                || super::js_object_get_field(header, field).bits() != value
                || names.len() + name.len() + 2 > MOST_BYTES
            {
                return None;
            }
            names.extend_from_slice(&(name.len() as u16).to_le_bytes());
            names.extend_from_slice(name);
        }
    }
    Some(names)
}
