//! `externref` values and the places of a store that keep them.
//!
//! An `externref` carries a payload the embedder chooses, never a JavaScript
//! value: this store cannot be scanned by a collector. The embedder releases a
//! payload when no call is active and [`perry_wasm_host_visit_externrefs`]
//! does not report it. wasmi frees neither tables, globals nor `ExternRef`s
//! before the store, so the list of places only grows, and one `ExternRef` is
//! kept per payload, because the embedder uses a released payload again.

use super::*;

#[derive(Default)]
struct ExternRefs {
    by_payload: HashMap<u64, ExternRef>,
    /// Every table and global of `externref`s in the store. A module's own
    /// ones are all exported, by `module_scan::expose` if not by itself.
    places: Vec<Extern>,
    /// Some place is out of reach, so nothing is known to be unused.
    lost: bool,
}

thread_local! {
    static EXTERNREFS: RefCell<ExternRefs> = RefCell::default();
}

/// The wasm value of `payload`; `JS_NULL_BITS` is `ref.null extern`.
pub(crate) fn externref_val(store: impl AsContextMut, payload: u64) -> Val {
    if payload == JS_NULL_BITS {
        return Val::ExternRef(Ref::Null);
    }
    EXTERNREFS.with_borrow_mut(|refs| {
        Val::from(
            *refs
                .by_payload
                .entry(payload)
                .or_insert_with(|| ExternRef::new(store, payload)),
        )
    })
}

/// Kind and bits of a number or an `externref`; `None` for other types.
pub(crate) fn val_to_wire(store: impl AsContext<Data = ()>, value: &Val) -> Option<(u8, u64)> {
    match value {
        Val::ExternRef(Ref::Null) => Some((WASM_VAL_KIND_EXTERNREF, JS_NULL_BITS)),
        Val::ExternRef(Ref::Val(value)) => value
            .data(store.as_context())
            .downcast_ref::<u64>()
            .map(|payload| (WASM_VAL_KIND_EXTERNREF, *payload)),
        value => val_kind_bits(value),
    }
}

/// Record a table or global that can hold `externref`s.
pub(crate) fn add_place(place: Extern) {
    EXTERNREFS.with_borrow_mut(|refs| refs.places.push(place));
}

/// `error` ended an instantiation. When a segment did not fit, functions of the
/// failed instance can be in an imported table already, and nothing leads to
/// the places that they use.
pub(crate) fn note_failed_instance(error: &wasmi::Error) {
    use wasmi::errors::{ErrorKind, InstantiationError};
    if matches!(
        error.kind(),
        ErrorKind::Memory(_)
            | ErrorKind::Table(_)
            | ErrorKind::Instantiation(InstantiationError::ElementSegmentDoesNotFit { .. })
    ) {
        EXTERNREFS.with_borrow_mut(|refs| refs.lost = true);
    }
}

/// Report every payload that a table or global holds, and return how many
/// elements and globals were read; `usize::MAX`, reporting nothing, when some
/// place is out of reach. References held by an active call are not reported,
/// so the embedder calls this only when there is none.
///
/// # Safety
/// `visit` may be called with `context` and must not call into this crate.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_visit_externrefs(
    visit: unsafe extern "C" fn(*mut c_void, u64),
    context: *mut c_void,
) -> usize {
    EXTERNREFS.with_borrow(|refs| {
        if refs.lost {
            return usize::MAX;
        }
        with_host_runtime(|runtime| {
            let report = |value: Val| {
                if let (Val::ExternRef(Ref::Val(_)), Some((_, payload))) =
                    (&value, val_to_wire(&runtime.store, &value))
                {
                    unsafe { visit(context, payload) };
                }
            };
            let mut read = 0;
            for place in &refs.places {
                match place {
                    Extern::Table(table) => {
                        let len = table.size(&runtime.store);
                        read += len as usize;
                        (0..len)
                            .filter_map(|index| table.get(&runtime.store, index))
                            .for_each(report);
                    }
                    Extern::Global(global) => {
                        read += 1;
                        report(global.get(&runtime.store));
                    }
                    _ => {}
                }
            }
            read
        })
        .unwrap_or(usize::MAX)
    })
}

/// Which of a function's first 32 parameters are `externref`s, as a bit set.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_func_externref_params(handle: *mut c_void) -> u32 {
    let Some(Extern::Func(function)) = extern_from_handle(handle) else {
        return 0;
    };
    with_host_runtime(|runtime| {
        let ty = function.ty(&runtime.store);
        let params = ty.params().iter().take(32).enumerate();
        params.fold(0, |set, (index, param)| {
            set | u32::from(*param == ValType::ExternRef) << index
        })
    })
    .unwrap_or(0)
}

/// Whether a table's elements are `externref`s.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_table_is_externref(handle: *mut c_void) -> i32 {
    let Some(Extern::Table(table)) = extern_from_handle(handle) else {
        return 0;
    };
    with_host_runtime(|runtime| i32::from(table.ty(&runtime.store).element() == ValType::ExternRef))
        .unwrap_or(0)
}
