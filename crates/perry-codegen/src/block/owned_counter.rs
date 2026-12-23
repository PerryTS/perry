//! Sendable function-local counter state, with module authorities detached.
use super::*;

pub(crate) struct OwnedCounter {
    value: Cell<u32>,
    map_entry_slots: RefCell<Vec<String>>,
    shadow_slot_written: Cell<bool>,
    call_epoch: Cell<u64>,
    byte_owner_root_slots: RefCell<Vec<String>>,
    eh_scopes: RefCell<Vec<EhScope>>,
    shadow_slot_allocas: RefCell<HashSet<String>>,
    null_guard_symbol: RefCell<Option<String>>,
    stable_packed_revalidation_slots: RefCell<Vec<String>>,
    byte_access_dirty_slots: RefCell<Vec<String>>,
    ta_holds: RefCell<Vec<super::reg_counter::TaHold>>,
    ta_hold_depth: Cell<u32>,
    guard_memo_slots: RefCell<Vec<String>>,
    gc_effects: RefCell<Option<Arc<crate::gc_call_effects::GcEffects>>>,
    cold_arm_labels: RefCell<HashSet<String>>,
    exact_i64_doubles: RefCell<HashMap<String, String>>,
    unsigned_index_i32s: RefCell<HashSet<String>>,
}
impl RegCounter {
    pub(crate) fn into_owned(self) -> OwnedCounter {
        let Self {
            value,
            map_entry_slots,
            shadow_slot_written,
            call_epoch,
            byte_owner_root_slots,
            eh_scopes,
            shadow_slot_allocas,
            preserve_none_fns,
            fn_infos,
            thread_guards,
            null_guard_symbol,
            stable_packed_revalidation_slots,
            byte_access_dirty_slots,
            ta_holds,
            ta_hold_depth,
            guard_memo_slots,
            gc_effects,
            cold_arm_labels,
            exact_i64_doubles,
            unsigned_index_i32s,
        } = self;
        drop((preserve_none_fns, fn_infos, thread_guards));
        OwnedCounter {
            value,
            map_entry_slots,
            shadow_slot_written,
            call_epoch,
            byte_owner_root_slots,
            eh_scopes,
            shadow_slot_allocas,
            null_guard_symbol,
            stable_packed_revalidation_slots,
            byte_access_dirty_slots,
            ta_holds,
            ta_hold_depth,
            guard_memo_slots,
            gc_effects,
            cold_arm_labels,
            exact_i64_doubles,
            unsigned_index_i32s,
        }
    }
}
impl OwnedCounter {
    pub(crate) fn into_builder(self) -> RegCounter {
        let Self {
            value,
            map_entry_slots,
            shadow_slot_written,
            call_epoch,
            byte_owner_root_slots,
            eh_scopes,
            shadow_slot_allocas,
            null_guard_symbol,
            stable_packed_revalidation_slots,
            byte_access_dirty_slots,
            ta_holds,
            ta_hold_depth,
            guard_memo_slots,
            gc_effects,
            cold_arm_labels,
            exact_i64_doubles,
            unsigned_index_i32s,
        } = self;
        RegCounter {
            value,
            map_entry_slots,
            shadow_slot_written,
            call_epoch,
            byte_owner_root_slots,
            eh_scopes,
            shadow_slot_allocas,
            null_guard_symbol,
            stable_packed_revalidation_slots,
            byte_access_dirty_slots,
            ta_holds,
            ta_hold_depth,
            guard_memo_slots,
            gc_effects,
            cold_arm_labels,
            exact_i64_doubles,
            unsigned_index_i32s,
            preserve_none_fns: RefCell::new(None),
            fn_infos: RefCell::new(None),
            thread_guards: RefCell::new(None),
        }
    }
}
