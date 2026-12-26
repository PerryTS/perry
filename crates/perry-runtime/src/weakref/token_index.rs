//! A large FinalizationRegistry's cells by unregister token.
//!
//! The internal slot `[[TokenTable]]` holds `[map, removed]`: a WeakMap from
//! each token to its record, or to an array of its records when it has more
//! than one, and how many cells of the registry's array are removed. The
//! WeakMap owns every hard part: a token that moves, one that dies (its entry
//! goes), and an array token that grew.
//!
//! The first `unregister` on a registry of more than [`SCANNED_CELLS`] cells
//! builds it, so a registry that never unregisters pays nothing. A removal
//! through it takes the token's entry too; a cleanup job, which removes cells
//! by position, drops the whole index, so no entry outlives its record.
use super::*;
use crate::gc::RuntimeHandle;
use crate::object::shaped_symbols;

/// Registries up to this large are scanned.
const SCANNED_CELLS: usize = 32;

const MAP: u32 = 0;
const REMOVED: u32 = 1;

/// Does `unregister` on a registry of `cells` cells go through the index? No
/// registry that answers no has one ([`unregister`] drops it on the way). A
/// host heap has its own rules for weak keys, so it keeps the scan.
pub(super) fn wanted(cells: usize) -> bool {
    #[cfg(feature = "external-gc")]
    if crate::gc::host_active() {
        return false;
    }
    cells > SCANNED_CELLS
}

fn slot_symbol() -> usize {
    unsafe {
        crate::object::runtime_layouts::runtime_symbol_of_atom(
            &crate::object::runtime_layouts::NP_SYMBOL_TOKEN_TABLE,
        )
    }
    .expect("an internal slot key is a runtime symbol") as usize
}

fn object_ptr(value: f64) -> *mut ObjectHeader {
    js_nanbox_get_pointer(value) as *mut ObjectHeader
}

/// The `[map, removed]` pair of `registry`, null when it has no index.
fn index_of(registry: *mut ObjectHeader) -> *mut ArrayHeader {
    match unsafe { shaped_symbols::own_private(registry, slot_symbol()) } {
        Some(bits) if bits != TAG_UNDEFINED => (bits & POINTER_MASK) as *mut ArrayHeader,
        _ => std::ptr::null_mut(),
    }
}

fn set_index(registry: *mut ObjectHeader, bits: u64) {
    unsafe {
        define_internal_slot(
            registry,
            &crate::object::runtime_layouts::NP_SYMBOL_TOKEN_TABLE,
            bits,
        );
    }
}

/// Forget `registry`'s index.
pub(super) fn discard(registry: *mut ObjectHeader) {
    if !index_of(registry).is_null() {
        set_index(registry, TAG_UNDEFINED);
    }
}

/// `value` as a token's record list; `None` for a single record.
fn record_list(value: f64) -> Option<*mut ArrayHeader> {
    crate::array::is_array_value_bits(value.to_bits())
        .then(|| js_nanbox_get_pointer(value) as *mut ArrayHeader)
}

/// Add `record` under `token` to the index, when `registry` has one.
pub(super) fn note_registered(
    registry: &RuntimeHandle<'_>,
    token: &RuntimeHandle<'_>,
    record: &RuntimeHandle<'_>,
) {
    let index = index_of(object_ptr(registry.get_nanbox_f64()));
    if index.is_null() {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let map = scope.root_nanbox_f64(js_array_get_f64(index, MAP));
    add(&map, token, record);
}

fn add(map: &RuntimeHandle<'_>, token: &RuntimeHandle<'_>, record: &RuntimeHandle<'_>) {
    let known = js_weakmap_get(map.get_nanbox_f64(), token.get_nanbox_f64());
    let scope = crate::gc::RuntimeHandleScope::new();
    let entry = scope.root_nanbox_f64(record.get_nanbox_f64());
    if !is_undefined_value(known) {
        let list = if let Some(list) = record_list(known) {
            list
        } else {
            let first = scope.root_nanbox_f64(known);
            js_array_push_f64(js_array_alloc(2), first.get_nanbox_f64())
        };
        let list = js_array_push_f64(list, record.get_nanbox_f64());
        entry.set_nanbox_f64(f64::from_bits(JSValue::array_ptr(list).bits()));
    }
    js_weakmap_set(
        map.get_nanbox_f64(),
        token.get_nanbox_f64(),
        entry.get_nanbox_f64(),
    );
}

/// Give `registry` an index of the cells it has.
fn build(registry: &RuntimeHandle<'_>) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let map = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(js_weakmap_new() as i64));
    let mut removed = 0usize;
    let len = finreg_cells(registry.get_nanbox_f64()).map_or(0, |(_, len)| len);
    for i in 0..len {
        // An insertion can collect, so the array is read again each time.
        let Some((entries, _)) = finreg_cells(registry.get_nanbox_f64()) else {
            return;
        };
        let cell = js_array_get_f64(entries, i as u32);
        let record = object_ptr(cell);
        if record.is_null() {
            continue;
        }
        if unsafe { finreg_cell_state(record) } == FinregCellState::Removed {
            removed += 1;
            continue;
        }
        let token = f64::from_bits(unsafe { object_field_bits(record, FINREG_RECORD_TOKEN_FIELD) });
        if is_undefined_value(token) {
            continue;
        }
        let one = crate::gc::RuntimeHandleScope::new();
        // The token becomes a strong local, read from a weak slot.
        let token = one.root_nanbox_f64(read_barrier::weak_read_barrier_f64(token.to_bits()));
        let record = one.root_nanbox_f64(cell);
        add(&map, &token, &record);
    }
    let index = js_array_push_f64(js_array_alloc(2), map.get_nanbox_f64());
    let index = js_array_push_f64(index, removed as f64);
    let index = scope.root_nanbox_u64(JSValue::array_ptr(index).bits());
    set_index(
        object_ptr(registry.get_nanbox_f64()),
        index.get_nanbox_u64(),
    );
}

/// Remove every cell of `registry` registered with `token`; true if there was
/// one.
pub(super) fn unregister(registry: &RuntimeHandle<'_>, token: &RuntimeHandle<'_>) -> bool {
    if index_of(object_ptr(registry.get_nanbox_f64())).is_null() {
        build(registry);
    }
    let index = index_of(object_ptr(registry.get_nanbox_f64()));
    // Nothing allocates from here to the rebuild.
    let map = js_array_get_f64(index, MAP);
    let known = js_weakmap_get(map, token.get_nanbox_f64());
    if is_undefined_value(known) {
        return false;
    }
    js_weakmap_delete(map, token.get_nanbox_f64());
    let mut gone = 0usize;
    let mut remove = |record: *mut ObjectHeader| {
        note_visit();
        if unsafe { finreg_cell_state(record) } != FinregCellState::Removed {
            remove_finreg_cell(record);
            gone += 1;
        }
    };
    match record_list(known) {
        Some(list) => {
            (0..js_array_length(list)).for_each(|i| remove(object_ptr(js_array_get_f64(list, i))))
        }
        None => remove(object_ptr(known)),
    }
    let removed = js_array_get_f64(index, REMOVED) as usize + gone;
    crate::array::js_array_set_f64(index, REMOVED, removed as f64);
    let len = finreg_cells(registry.get_nanbox_f64()).map_or(0, |(_, len)| len);
    if finreg_cells_sparse(removed, len) {
        crate::array::js_array_set_f64(index, REMOVED, 0.0);
        rebuild_finreg_cells(registry.get_nanbox_f64());
        // Inside a cleanup callback the job has removed cells `removed` does
        // not count, so only the new array tells how many are left.
        let left = finreg_cells(registry.get_nanbox_f64()).map_or(0, |(_, len)| len);
        if !wanted(left) {
            discard(object_ptr(registry.get_nanbox_f64()));
        }
    }
    gone > 0
}

#[cfg(test)]
thread_local! {
    static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[inline(always)]
fn note_visit() {
    #[cfg(test)]
    VISITS.with(|visits| visits.set(visits.get() + 1));
}

#[cfg(test)]
#[path = "token_index_tests.rs"]
mod tests;
