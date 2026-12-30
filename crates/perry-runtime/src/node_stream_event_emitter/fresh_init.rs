//! `EventEmitter.init` on a receiver that has none of the emitter's keys, the
//! usual case (`new EventEmitter()`, `super()` of a subclass): one proof that
//! the keys are absent and that no prototype answers or intercepts them, then
//! one store per key.
use super::*;
use crate::object::native_instance_layout::emitter_prototype_is_sealed;
use crate::object::{ObjectHeader, key_attrs, shaped_symbols};

/// The keys `EventEmitter.init` creates, in its order.
const KEYS: u32 = 5;
const EVENTS: usize = 0;
const EVENTS_COUNT: usize = 1;
const SHAPE_MODE: usize = 2;
const MAX_LISTENERS: usize = 3;
const CAPTURE: usize = 4;

/// Initialize `target` as `init` does without options. `false`, having
/// changed nothing, when the ordinary steps must decide. Can collect.
pub(crate) fn init_fresh_emitter(target: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    // The live prototype gives the capture default. While it is the sealed one
    // and unwritten, that Get reads data and runs no code.
    let shared = super::super::constructors::event_emitter_prototype_value("EventEmitter");
    // SAFETY: a live value.
    if !unsafe { emitter_prototype_is_sealed(shared) } {
        return false;
    }
    let capture = {
        use crate::object::slot_value::SlotValue;
        scope.root_nanbox_f64(capture_default::read_default().bits())
    };
    // SAFETY: the target is rooted.
    let Some(slots) = (unsafe { absent_slots(&target) }) else {
        return false;
    };
    let events = new_events_object();
    let values = [
        (EVENTS, events),
        (EVENTS_COUNT, 0.0),
        (SHAPE_MODE, bool_value(false)),
        (MAX_LISTENERS, undefined_value()),
        (CAPTURE, capture.get_nanbox_f64()),
    ];
    let obj = super::super::raw_ptr_from_value(target.get_nanbox_f64()) as *mut ObjectHeader;
    for (key, value) in values {
        // SAFETY: the allocation above ran no program code, so the slots are
        // still the inline holes of the live target, filled in key order.
        unsafe {
            crate::object::store_object_field_slot(obj, slots[key] as usize, value.to_bits())
        };
    }
    true
}

/// The slots of [`KEYS`] on `target`: its layout leads with them, every slot
/// of the layout is a hole, the object is extensible, and its prototypes have
/// none of the keys up to the sealed `EventEmitter.prototype`.
///
/// # Safety
/// `target` holds a live value.
unsafe fn absent_slots(target: &crate::gc::RuntimeHandle<'_>) -> Option<[u32; KEYS as usize]> {
    use crate::object::runtime_layouts::{
        NP_SYMBOL_K_CAPTURE, NP_SYMBOL_SHAPE_MODE, bound_runtime_symbol,
    };
    const LOCKED: u16 =
        crate::gc::OBJ_FLAG_FROZEN | crate::gc::OBJ_FLAG_SEALED | crate::gc::OBJ_FLAG_NO_EXTEND;
    let shape_mode = bound_runtime_symbol(&NP_SYMBOL_SHAPE_MODE)?;
    let capture = bound_runtime_symbol(&NP_SYMBOL_K_CAPTURE)?;
    // Only an ordinary object may be asked for its prototype here: a Proxy
    // runs its trap, and `undefined` throws another error than `init` does.
    ordinary_object(target.get_nanbox_f64())?;
    if !prototypes_lack_state(target.get_nanbox_f64(), [shape_mode, capture]) {
        return None;
    }
    // Reread: the walk may have made a prototype object.
    let (obj, flags) = ordinary_object(target.get_nanbox_f64())?;
    if flags & LOCKED != 0 || crate::object::overflow::has_overflow(obj) {
        return None;
    }
    let keys = crate::object::object_keys(obj);
    let count = keys.count();
    if count < KEYS
        || count > crate::object::object_inline_capacity(obj)
        || (0..count).any(|slot| slot_bits(obj, slot) != crate::value::TAG_HOLE)
    {
        return None;
    }
    let mut slots = [0; KEYS as usize];
    for (at, slot) in (0..KEYS).zip(&mut slots) {
        let key = keys.get(at);
        let expected = match at as usize {
            EVENTS => string_key_is(key, EVENTS_KEY),
            EVENTS_COUNT => string_key_is(key, EVENTS_COUNT_KEY),
            MAX_LISTENERS => string_key_is(key, MAX_LISTENERS_KEY),
            SHAPE_MODE => key.bits() == crate::value::POINTER_TAG | shape_mode as u64,
            _ => key.bits() == crate::value::POINTER_TAG | capture as u64,
        };
        *slot = keys.storage_slot(at);
        if !expected
            || *slot >= count
            || key_attrs::keys_entry(keys.arr(), at) != key_attrs::ENTRY_OPTIONAL
        {
            return None;
        }
    }
    Some(slots)
}

fn string_key_is(key: JSValue, name: &[u8]) -> bool {
    key.is_string() && {
        let text = key.as_string_ptr();
        // SAFETY: a key list holds live strings.
        unsafe {
            std::slice::from_raw_parts(crate::string::string_data(text), (*text).byte_len as usize)
                == name
        }
    }
}

/// Do the prototypes between `target` and the sealed, unwritten
/// `EventEmitter.prototype` have no own key of the emitter's state? Then its
/// `_events` and `_maxListeners` read `undefined`, and a store creates an own
/// property.
unsafe fn prototypes_lack_state(target: f64, symbols: [usize; 2]) -> bool {
    const LEVELS: usize = 8;
    let mut hop = target;
    for _ in 0..LEVELS {
        hop = crate::object::js_object_get_prototype_of(hop);
        if emitter_prototype_is_sealed(hop) {
            return true;
        }
        let Some((proto, flags)) = ordinary_object(hop) else {
            return false;
        };
        if crate::object::overflow::has_overflow(proto)
            || [EVENTS_KEY, EVENTS_COUNT_KEY, MAX_LISTENERS_KEY]
                .iter()
                .any(|name| own_data_slot(proto, flags, name) != Some(None))
            || symbols
                .iter()
                .any(|&symbol| shaped_symbols::position(proto, symbol).is_some())
        {
            return false;
        }
    }
    false
}
