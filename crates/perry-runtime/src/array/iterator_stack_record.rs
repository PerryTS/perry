//! Cold protocol and completion operations over a caller-owned GC stack range.
use crate::collection_iter_object::{make_pair_array, next_collection_entry};
use crate::object::map_set_subclass::CollectionBacking;
use crate::value::{JSValue, TAG_UNDEFINED};
use perry_abi::{
    RECORD_OP_ABRUPT, RECORD_OP_FINISH, RECORD_OP_FINISH_THROW, RECORD_OP_NEXT,
    RECORD_OP_NEXT_UNPAIRED, RECORD_OP_NEXT_VIEWED, RECORD_OP_NEXT_VIEWED_KEY, RECORD_OP_PAIR,
    RECORD_OP_READ, RECORD_OP_STEP,
};

/// All six words are mutable roots in the caller's native home map (or its
/// shadow frame). Numeric words decode to no heap pointer. Never keep a Rust
/// reference or pre-collection copy of a field across reentry.
#[repr(C)]
pub struct ArrayStackRecord {
    pub payload: f64,
    pub next: f64,
    pub index: f64,
    pub state: f64,
    pub protocol: f64,
    pub value: f64,
}

/// Enter a loop over a Map or a Set directly. `next` holds the raw cursor (a
/// number, which no captured `next` function is) and `state` holds the
/// compaction epoch it counts from.
pub(super) unsafe fn enter_collection(
    record: *mut ArrayStackRecord,
    collection: CollectionBacking,
) {
    let raw = match collection {
        CollectionBacking::Map(map) => map as i64,
        CollectionBacking::Set(set) => set as i64,
    };
    let payload = crate::value::js_nanbox_pointer(raw);
    // GC_STORE_AUDIT(STACK): the caller publishes this whole home range.
    std::ptr::write_volatile(std::ptr::addr_of_mut!((*record).payload), payload);
    // GC_STORE_AUDIT(STACK): numbers.
    std::ptr::write_volatile(std::ptr::addr_of_mut!((*record).next), 0.0);
    std::ptr::write_volatile(std::ptr::addr_of_mut!((*record).state), 0.0);
}

/// One step of a collection record. Returns done. With `unpaired`, the entry of
/// a Map leaves its key in `value` and its value in `index`.
unsafe fn step_collection(record: *mut ArrayStackRecord, unpaired: bool) -> bool {
    let payload = std::ptr::read_volatile(std::ptr::addr_of!((*record).payload));
    let cursor = std::ptr::read_volatile(std::ptr::addr_of!((*record).next)) as u32;
    let epoch = std::ptr::read_volatile(std::ptr::addr_of!((*record).state)) as u32;
    let raw = crate::value::js_nanbox_get_pointer(payload) as usize;
    let is_map = crate::value::addr_class::pointer_value_header(payload.to_bits())
        .is_some_and(|header| header.obj_type == crate::gc::GC_TYPE_MAP);
    let collection = if is_map {
        CollectionBacking::Map(raw as *mut crate::map::MapHeader)
    } else {
        CollectionBacking::Set(raw as *mut crate::set::SetHeader)
    };
    let Some(entry) = next_collection_entry(collection, cursor, epoch) else {
        clear_record(record);
        return true;
    };
    // GC_STORE_AUDIT(STACK): numbers.
    std::ptr::write_volatile(
        std::ptr::addr_of_mut!((*record).next),
        f64::from(entry.cursor),
    );
    std::ptr::write_volatile(
        std::ptr::addr_of_mut!((*record).state),
        f64::from(entry.epoch),
    );
    let value = if is_map {
        if unpaired {
            // GC_STORE_AUDIT(STACK): the caller publishes this whole home range.
            std::ptr::write_volatile(std::ptr::addr_of_mut!((*record).index), entry.value);
            entry.key
        } else {
            // The pair may collect. The record's own word keeps the collection.
            make_pair_array(entry.key, entry.value)
        }
    } else {
        entry.value
    };
    // GC_STORE_AUDIT(STACK): the caller publishes this whole home range.
    std::ptr::write_volatile(std::ptr::addr_of_mut!((*record).value), value);
    false
}

/// Release before a reentrant call, after its arguments have been placed in
/// RuntimeHandleScope. Perry's JS unwinder skips Rust cleanups, so neither Drop
/// nor a post-call clear can own the escaping path.
pub(super) unsafe fn clear_record(record: *mut ArrayStackRecord) {
    let absent = f64::from_bits(TAG_UNDEFINED);
    // GC_STORE_AUDIT(STACK): transfer from the caller range to rooted call arguments.
    std::ptr::write_volatile(std::ptr::addr_of_mut!((*record).payload), absent);
    // GC_STORE_AUDIT(STACK): transfer from the caller range to rooted call arguments.
    std::ptr::write_volatile(std::ptr::addr_of_mut!((*record).next), absent);
    // GC_STORE_AUDIT(STACK): transfer from the caller range to rooted call arguments.
    std::ptr::write_volatile(std::ptr::addr_of_mut!((*record).value), absent);
}

crate::cteval!(pure);
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_array_record_stack_dispatch(
    record: *mut ArrayStackRecord,
    op: u32,
) -> f64 {
    macro_rules! read {
        ($field:ident) => {
            std::ptr::read_volatile(std::ptr::addr_of!((*record).$field))
        };
    }
    macro_rules! write {
        ($field:ident, $value:expr_2021) => {
            // GC_STORE_AUDIT(STACK): the caller publishes this whole home range.
            std::ptr::write_volatile(std::ptr::addr_of_mut!((*record).$field), $value)
        };
    }
    if op == RECORD_OP_PAIR {
        return make_pair_array(read!(value), read!(index));
    }
    let unpaired = op == RECORD_OP_NEXT_UNPAIRED;
    let takes_key = op == RECORD_OP_NEXT_VIEWED_KEY;
    let viewed_array = takes_key || op == RECORD_OP_NEXT_VIEWED;
    let op = if unpaired || viewed_array {
        RECORD_OP_NEXT
    } else {
        op
    };
    let collection = !viewed_array
        && read!(protocol) != 0.0
        && JSValue::from_bits(read!(next).to_bits()).is_number();
    if collection && matches!(op, RECORD_OP_STEP | RECORD_OP_NEXT) {
        return f64::from_bits(if step_collection(record, unpaired) {
            crate::value::TAG_TRUE
        } else {
            crate::value::TAG_FALSE
        });
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let payload = scope.root_nanbox_f64(read!(payload));
    // Completion may need an error; Capture/Step need captured next instead.
    let auxiliary = scope.root_nanbox_f64(if op == RECORD_OP_FINISH_THROW {
        read!(value)
    } else {
        read!(next)
    });
    let index = read!(index);
    // Closing a collection's intrinsic iterator is unobservable.
    let state = if collection { 2.0 } else { read!(state) };
    let protocol = if viewed_array { 0.0 } else { read!(protocol) };
    clear_record(record);
    match op {
        RECORD_OP_STEP | RECORD_OP_NEXT if op == RECORD_OP_STEP || protocol != 0.0 => {
            let done = super::iterator_step::js_iterator_step(
                payload.get_nanbox_f64(),
                auxiliary.get_nanbox_f64(),
                std::ptr::addr_of_mut!((*record).value),
            );
            if done == 0 {
                write!(payload, payload.get_nanbox_f64());
                write!(next, auxiliary.get_nanbox_f64());
            }
            return f64::from_bits(if done != 0 {
                crate::value::TAG_TRUE
            } else {
                crate::value::TAG_FALSE
            });
        }
        RECORD_OP_FINISH | RECORD_OP_FINISH_THROW => {
            let flags = u32::from(protocol != 0.0)
                | (u32::from(state == 2.0) << 1)
                | (u32::from(op == RECORD_OP_FINISH_THROW) << 2);
            // Completion's result is the operation's result: the pending
            // error for a throw completion, which the caller rethrows.
            return super::iterator_record_cleanup::js_array_record_finish(
                payload.get_nanbox_f64(),
                index,
                if op == RECORD_OP_FINISH_THROW {
                    auxiliary.get_nanbox_f64()
                } else {
                    f64::from_bits(TAG_UNDEFINED)
                },
                flags,
            );
        }
        RECORD_OP_NEXT => {
            let raw = crate::value::js_nanbox_get_pointer(payload.get_nanbox_f64())
                as *const super::ArrayHeader;
            let len = super::js_array_length(raw);
            if index >= len as f64 {
                return f64::from_bits(crate::value::TAG_TRUE);
            }
            let raw = crate::value::js_nanbox_get_pointer(payload.get_nanbox_f64())
                as *const super::ArrayHeader;
            let value = if takes_key {
                f64::from_bits(TAG_UNDEFINED)
            } else {
                super::js_array_get_f64(raw, index as u32)
            };
            let current = super::iterator_step::record_current_head(payload.get_nanbox_f64(), true);
            write!(payload, current);
            write!(value, value);
            if viewed_array {
                // `clear_record` took the number that says the record has no
                // iterator to close.
                write!(next, 0.0);
            }
            return f64::from_bits(crate::value::TAG_FALSE);
        }
        RECORD_OP_READ => {
            let value = super::js_array_get_f64(
                crate::value::js_nanbox_get_pointer(payload.get_nanbox_f64())
                    as *const super::ArrayHeader,
                index as u32,
            );
            // The counted loop continues from its sole mutable payload home.
            write!(
                payload,
                super::iterator_step::record_current_head(payload.get_nanbox_f64(), false)
            );
            return value;
        }
        RECORD_OP_ABRUPT => super::iterator_record_cleanup::js_array_record_abrupt(
            payload.get_nanbox_f64(),
            index,
            state,
            u32::from(protocol != 0.0),
        ),
        _ => unreachable!("compiler-owned stack-record operation"),
    }
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAY_STACK_DISPATCH: unsafe extern "C-unwind" fn(*mut ArrayStackRecord, u32) -> f64 =
    js_array_record_stack_dispatch;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn array_stack_record_fields_are_rewritten_by_moving_collection() {
        let _nursery = crate::gc::CopyingNurseryTestGuard::new(6);
        let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _evacuate = crate::gc::knob_overrides::ForcedEvacuationTestGuard::on();
        let _verify = crate::gc::knob_overrides::VerifyEvacuationTestGuard::on();
        {
            let mut record = ArrayStackRecord {
                payload: crate::value::js_nanbox_pointer(super::super::js_array_alloc(0) as i64),
                next: crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
                    b"captured".as_ptr(),
                    8,
                ) as i64),
                index: 3.0,
                state: 0.0,
                protocol: 1.0,
                value: crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64),
            };
            let before = [
                record.payload.to_bits(),
                record.next.to_bits(),
                record.value.to_bits(),
            ];
            crate::gc::js_shadow_slot_bind(0, std::ptr::addr_of_mut!(record.payload).cast());
            crate::gc::js_shadow_slot_bind(1, std::ptr::addr_of_mut!(record.next).cast());
            crate::gc::js_shadow_slot_bind(5, std::ptr::addr_of_mut!(record.value).cast());
            let cycles = crate::gc::collections_run();
            crate::gc::gc_collect_minor();
            assert!(
                crate::gc::collections_run() > cycles,
                "the test must actually copy"
            );
            for (old, new) in before
                .into_iter()
                .zip([record.payload, record.next, record.value])
            {
                assert!(
                    crate::gc::kept_in_place(old, new.to_bits()),
                    "page heap: the value must name the same cell after the call, and a collection must have reached it"
                );
                let raw = (new.to_bits() & crate::value::POINTER_MASK) as usize;
                assert!(crate::arena::pointer_in_nursery(raw));
            }
            assert_eq!(
                (record.index, record.state, record.protocol),
                (3.0, 0.0, 1.0)
            );
        }
    }

    /// A throw completion (op 4) returns the pending error; the compiled
    /// catch rethrows exactly that value. Dropping it rethrew `undefined`
    /// from every `for...of` body throw on targets that lower the iterator
    /// cleanup as a registered catch (all but x86_64 linux-gnu).
    #[test]
    fn throw_completion_returns_the_pending_error() {
        let mut record = ArrayStackRecord {
            payload: f64::from_bits(TAG_UNDEFINED),
            next: f64::from_bits(TAG_UNDEFINED),
            value: 33.0,
            index: 1.0,
            state: 2.0,
            protocol: 0.0,
        };
        let result = unsafe { js_array_record_stack_dispatch(&mut record, 4) };
        assert_eq!(result.to_bits(), 33.0f64.to_bits());
    }

    #[test]
    fn stack_record_release_is_complete_and_preserves_scalars() {
        let mut record = ArrayStackRecord {
            payload: 11.0,
            next: 22.0,
            value: 33.0,
            index: 4.0,
            state: 0.0,
            protocol: 1.0,
        };
        unsafe {
            clear_record(&mut record);
        }
        for word in [record.payload, record.next, record.value] {
            assert_eq!(
                word.to_bits(),
                TAG_UNDEFINED,
                "every transferred word must be released before reentry"
            );
        }
        assert_eq!(
            (record.index, record.state, record.protocol),
            (4.0, 0.0, 1.0)
        );
    }
    #[test]
    fn stack_record_read_uses_the_existing_getter_and_retains_payload() {
        let _stable = crate::gc::GcSuppressScope::new();
        unsafe {
            let array = super::super::js_array_alloc(2);
            let array = super::super::js_array_push_f64(array, 11.0);
            let array = super::super::js_array_push_f64(array, 17.0);
            let mut record = ArrayStackRecord {
                payload: crate::value::js_nanbox_pointer(array as i64),
                next: f64::from_bits(TAG_UNDEFINED),
                value: f64::from_bits(TAG_UNDEFINED),
                index: 1.0,
                state: 2.0,
                protocol: 0.0,
            };
            assert_eq!(js_array_record_stack_dispatch(&mut record, 5), 17.0);
            assert_eq!(
                record.payload.to_bits(),
                crate::value::js_nanbox_pointer(array as i64).to_bits()
            );
            assert_eq!(record.next.to_bits(), TAG_UNDEFINED);
            assert_eq!(record.value.to_bits(), TAG_UNDEFINED);
        }
    }
    #[test]
    fn stack_record_next_uses_live_array_bounds_and_one_value() {
        let _stable = crate::gc::GcSuppressScope::new();
        unsafe {
            let array = super::super::js_array_alloc(2);
            let array = super::super::js_array_push_f64(array, 11.0);
            let array = super::super::js_array_push_f64(array, 17.0);
            let mut record = ArrayStackRecord {
                payload: crate::value::js_nanbox_pointer(array as i64),
                next: f64::from_bits(TAG_UNDEFINED),
                value: f64::from_bits(TAG_UNDEFINED),
                index: 1.0,
                state: 2.0,
                protocol: 0.0,
            };
            assert_eq!(
                js_array_record_stack_dispatch(&mut record, 6).to_bits(),
                crate::value::TAG_FALSE
            );
            assert_eq!(record.value, 17.0);
            assert_eq!(
                record.payload.to_bits(),
                crate::value::js_nanbox_pointer(array as i64).to_bits()
            );
            record.index = 2.0;
            assert_eq!(
                js_array_record_stack_dispatch(&mut record, 6).to_bits(),
                crate::value::TAG_TRUE
            );
            assert_eq!(record.payload.to_bits(), TAG_UNDEFINED);
            assert_eq!(record.value.to_bits(), TAG_UNDEFINED);
        }
    }
    /// The record of a loop over a view of an array stays one with no iterator.
    #[test]
    fn a_viewed_array_steps_by_index_in_protocol_mode() {
        let _stable = crate::gc::GcSuppressScope::new();
        unsafe {
            let array = super::super::js_array_push_f64(super::super::js_array_alloc(1), 17.0);
            let mut record = ArrayStackRecord {
                payload: crate::value::js_nanbox_pointer(array as i64),
                next: 0.0,
                value: f64::from_bits(TAG_UNDEFINED),
                index: 0.0,
                state: 0.0,
                protocol: 1.0,
            };
            assert_eq!(
                js_array_record_stack_dispatch(&mut record, 9).to_bits(),
                crate::value::TAG_FALSE
            );
            assert_eq!((record.value, record.next), (17.0, 0.0));
            record.index = 1.0;
            assert_eq!(
                js_array_record_stack_dispatch(&mut record, 9).to_bits(),
                crate::value::TAG_TRUE
            );
            assert_eq!(record.payload.to_bits(), TAG_UNDEFINED);
        }
    }
    #[test]
    fn stack_record_abi_is_six_gc_words() {
        assert_eq!(std::mem::size_of::<ArrayStackRecord>(), 48);
        assert_eq!(std::mem::offset_of!(ArrayStackRecord, next), 8);
        assert_eq!(std::mem::offset_of!(ArrayStackRecord, index), 16);
        assert_eq!(std::mem::offset_of!(ArrayStackRecord, state), 24);
        assert_eq!(std::mem::offset_of!(ArrayStackRecord, protocol), 32);
        assert_eq!(std::mem::offset_of!(ArrayStackRecord, value), 40);
    }
}
