//! Instance facts are owned by a stable collecting native cell. The host's
//! opaque context word names that cell, while every JS wrapper owns an edge.
use crate::native_handle::NativeHandleHeader;
use crate::value::JSValue;
use std::ffi::c_void;
const TYPE_ID: u64 = 0x1179_8efb_4213_c8ac;
static VTABLE: crate::native_payload::PayloadVTable = crate::native_payload::PayloadVTable {
    drop: drop_state,
    stream: None,
    release: crate::native_payload::ReleaseKind::Leaf,
};
unsafe extern "C" fn drop_state(resource: *mut c_void, _hint: *mut c_void) {
    drop(Box::from_raw(resource.cast::<u8>()));
}
/// Slots of the context's bag.
const IMPORTS: u32 = 0;
/// The Memory objects of the instance's memory index space, by index.
const MEMORIES: u32 = 1;
/// The contexts this one can pass control or function references to.
const LINKS: u32 = 2;
/// A Map from the host's number of a wasm function to its one function object.
/// The key is an `f64`. The upper word of a number is its store, so it is exact
/// until a process has made 2^21 stores (a thread has one, or one per page reload).
const FUNCTIONS: u32 = 3;
pub(crate) fn new(imports: f64) -> f64 {
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let bag = crate::array::js_array_alloc_with_length(4);
        crate::array::js_array_set_f64(bag, IMPORTS, imports);
        // The payload only marks the cell as a context.
        let cell = crate::native_handle::native_handle_new_rust_payload(
            Box::into_raw(Box::new(0u8)).cast(),
            TYPE_ID,
            &VTABLE,
            "Perry.Wasm.InstanceState",
            false,
        );
        crate::gc::runtime_store_gc_jsvalue_slot(
            cell as usize,
            std::ptr::addr_of_mut!((*cell).owner) as usize,
            crate::value::js_nanbox_pointer(bag as i64).to_bits(),
        );
        crate::value::js_nanbox_pointer(cell as i64)
    }
}
pub(crate) fn token(context: f64) -> u64 {
    context.to_bits() & crate::value::POINTER_MASK
}
unsafe fn cell(context: f64) -> Option<*mut NativeHandleHeader> {
    let value = JSValue::from_bits(context.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let cell = value.as_pointer::<NativeHandleHeader>() as *mut NativeHandleHeader;
    let header = crate::value::addr_class::try_read_tracked_gc_header(cell as usize)?;
    if header.as_ref().obj_type != crate::gc::GC_TYPE_NATIVE_HANDLE {
        return None;
    }
    (!crate::native_handle::native_handle_rust_payload_ptr(cell, TYPE_ID).is_null()).then_some(cell)
}
fn load(context: f64, slot: u32) -> f64 {
    unsafe {
        let Some(cell) = cell(context) else {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        };
        let bag = JSValue::from_bits((*cell).owner);
        if !bag.is_pointer() {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        }
        crate::array::js_array_get_f64(bag.as_pointer::<crate::array::ArrayHeader>(), slot)
    }
}
pub(crate) fn imports(token: u64) -> f64 {
    load(crate::value::js_nanbox_pointer(token as i64), IMPORTS)
}
fn store(context: f64, slot: u32, value: f64) {
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let cell = cell(context).expect("live Wasm instance context");
        let bag = JSValue::from_bits((*cell).owner).as_pointer::<crate::array::ArrayHeader>();
        crate::array::js_array_set_f64(bag as *mut crate::array::ArrayHeader, slot, value);
    }
}
/// The array in `slot` of the context's bag, if the context has one yet.
fn list(context: f64, slot: u32) -> Option<*mut crate::array::ArrayHeader> {
    let list = JSValue::from_bits(load(context, slot).to_bits());
    list.is_pointer()
        .then(|| list.as_pointer::<crate::array::ArrayHeader>() as *mut _)
}
fn list_len(context: f64, slot: u32) -> usize {
    list(context, slot).map_or(0, |list| crate::array::js_array_length(list) as usize)
}
fn push(context: f64, slot: u32, value: f64) {
    let _no_move = crate::gc::GcSuppressScope::new();
    let list = list(context, slot).unwrap_or_else(|| crate::array::js_array_alloc(0));
    let list = crate::array::js_array_push_f64(list, value);
    store(context, slot, crate::value::js_nanbox_pointer(list as i64));
}
/// How many indices of the instance's memory index space the context holds.
pub(crate) fn memory_count(context: f64) -> usize {
    list_len(context, MEMORIES)
}
/// The Memory object at `index` of the instance's memory index space.
pub(crate) fn memory(context: f64, index: usize) -> Option<f64> {
    let memories = list(context, MEMORIES)?;
    if index >= memory_count(context) {
        return None;
    }
    let memory = crate::array::js_array_get_f64(memories, index as u32);
    JSValue::from_bits(memory.to_bits())
        .is_pointer()
        .then_some(memory)
}
/// Record the Memory object at `index`.
pub(crate) fn set_memory(context: f64, index: usize, memory: f64) {
    let _no_move = crate::gc::GcSuppressScope::new();
    while memory_count(context) <= index {
        push(
            context,
            MEMORIES,
            f64::from_bits(crate::value::TAG_UNDEFINED),
        );
    }
    let memories = list(context, MEMORIES).expect("just filled");
    crate::array::js_array_set_f64(memories, index as u32, memory);
}
fn has_link(context: f64, other: f64) -> bool {
    list(context, LINKS).is_some_and(|links| {
        (0..list_len(context, LINKS)).any(|index| {
            crate::array::js_array_get_f64(links, index as u32).to_bits() == other.to_bits()
        })
    })
}
/// Two instances (or an instance and a table) share a function, a table or a
/// global, so wasm code of either can come to run code of the other: a call
/// passes function references both ways.
pub(crate) fn link(a: f64, b: f64) {
    let _no_move = crate::gc::GcSuppressScope::new();
    if a.to_bits() == b.to_bits()
        || unsafe { cell(a).is_none() || cell(b).is_none() }
        || has_link(a, b)
    {
        return;
    }
    push(a, LINKS, b);
    push(b, LINKS, a);
}
/// Every context whose code a call into one of `contexts` can run, `contexts`
/// included. The caller keeps the collector from moving anything.
pub(crate) fn reachable(contexts: Vec<f64>) -> Vec<f64> {
    let mut seen = std::collections::HashSet::new();
    let mut found = contexts;
    found.retain(|context| unsafe { cell(*context).is_some() } && seen.insert(context.to_bits()));
    let mut next = 0;
    while next < found.len() {
        let context = found[next];
        next += 1;
        if let Some(links) = list(context, LINKS) {
            for index in 0..list_len(context, LINKS) {
                let other = crate::array::js_array_get_f64(links, index as u32);
                if seen.insert(other.to_bits()) {
                    found.push(other);
                }
            }
        }
    }
    found
}
/// The function object of the wasm function `id`, when `context` or one it
/// links to has made it. `context` keeps what a linked one had, so that only
/// the first read of a function walks the links.
pub(crate) fn function(context: f64, id: u64) -> Option<f64> {
    let _no_move = crate::gc::GcSuppressScope::new();
    own_function(context, id).or_else(|| {
        let function = reachable(vec![context])
            .into_iter()
            .find_map(|linked| own_function(linked, id))?;
        set_function(context, id, function);
        Some(function)
    })
}
fn own_function(context: f64, id: u64) -> Option<f64> {
    let functions = JSValue::from_bits(load(context, FUNCTIONS).to_bits());
    if !functions.is_pointer() {
        return None;
    }
    let function = crate::map::js_map_get(functions.as_pointer(), id as f64);
    JSValue::from_bits(function.to_bits())
        .is_pointer()
        .then_some(function)
}
/// Record the function object of the wasm function `id`.
pub(crate) fn set_function(context: f64, id: u64, function: f64) {
    let _no_move = crate::gc::GcSuppressScope::new();
    if unsafe { cell(context).is_none() } {
        return;
    }
    let functions = JSValue::from_bits(load(context, FUNCTIONS).to_bits());
    let functions = if functions.is_pointer() {
        functions.as_pointer::<crate::map::MapHeader>() as *mut _
    } else {
        crate::map::js_map_alloc(0)
    };
    let functions = crate::map::js_map_set(functions, id as f64, function);
    store(
        context,
        FUNCTIONS,
        crate::value::js_nanbox_pointer(functions as i64),
    );
}
pub(crate) fn attach(owner: f64, context: f64) {
    let _no_move = crate::gc::GcSuppressScope::new();
    let owner = JSValue::from_bits(owner.to_bits());
    if !owner.is_pointer() {
        return;
    }
    unsafe {
        crate::object::owned_state_bag::store(
            owner.as_pointer::<u8>() as usize,
            crate::object::owned_state_bag::WASM_INSTANCE,
            context,
        );
    }
}
pub(crate) fn from_owner(owner: f64) -> f64 {
    let owner = JSValue::from_bits(owner.to_bits());
    unsafe {
        if owner.is_pointer() {
            crate::object::owned_state_bag::load(
                owner.as_pointer::<u8>() as usize,
                crate::object::owned_state_bag::WASM_INSTANCE,
            )
        } else {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
    }
}
