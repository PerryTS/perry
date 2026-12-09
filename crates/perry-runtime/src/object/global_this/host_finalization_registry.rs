//! `FinalizationRegistry` (ECMA-262 26.2) for a native host realm.
//!
//! A registry is an internal-slot object (reserved class id) whose internal
//! slots (private keys of its layout) hold [[CleanupCallback]] and the [[Cells]] list, and which owns an object-owned
//! weak storage (the cppgc-ephemeron cell WeakMap uses) mapping each target to
//! the indices of its cells. The target is never a strong edge: when the
//! collector proves it dead it unlinks the storage entry, so the target's
//! cells are exactly the live cells no remaining entry names. Unregister
//! tokens live in a second weak storage (token -> cell indices), so a token
//! is never kept alive by its registry either.
//!
//! After a collection that cleared weak entries the host posts a task
//! (HostEnqueueFinalizationRegistryCleanupJob); the task asks each live
//! registry for its newly collected cells' holdings
//! ([`perry_host_finalization_registry_take_cleared_v1`]) and calls the
//! cleanup callback with each, reporting exceptions like any task callback.
use super::host_core_intrinsics::{completion, define_data, factory_function, protected};
use crate::{
    closure::{ClosureHeader, JsFunctionInfo, JsThis},
    gc::RuntimeHandleScope,
    object::{
        host_objects::HostObjectResult, js_object_alloc, js_object_get_field, js_object_set_field,
        ObjectHeader,
    },
    value::{JSValue, POINTER_MASK, TAG_FALSE, TAG_TRUE, TAG_UNDEFINED},
};

/// Reserved class ids (scripts/class_id_collisions.py).
pub(crate) const FINALIZATION_REGISTRY_CLASS_ID: u32 = 0xFFFF_00E2;
const TOKEN_TABLE_CLASS_ID: u32 = 0xFFFF_00E3;

const F_CLEANUP: u32 = 0;
const F_CELLS: u32 = 1; // flat array: [holdings, state] per cell
const F_TOKENS: u32 = 2; // the token table object (owns the token weak storage)
const REGISTRY_FIELDS: u32 = 3;
/// The registry's internal slots, in field order: private runtime-symbol keys
/// of its own layout (never a property; a program property added to the
/// registry takes a slot after them), read and written by storage slot.
const REGISTRY_SLOTS: [&crate::object::layout_desc::StaticAtom; REGISTRY_FIELDS as usize] = [
    &crate::object::runtime_layouts::NP_SYMBOL_CLEANUP_CALLBACK,
    &crate::object::runtime_layouts::NP_SYMBOL_FINALIZATION_CELLS,
    &crate::object::runtime_layouts::NP_SYMBOL_TOKEN_TABLE,
];

/// Cell states (the second word of each cell).
const CELL_LIVE: f64 = 1.0;
const CELL_DONE: f64 = 0.0;

const FLAGS: u32 =
    crate::closure::FN_BUILTIN | crate::closure::FN_STRICT | crate::closure::FN_NON_CONSTRUCTOR;

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}
fn type_error(message: &str) -> ! {
    crate::object::throw_object_type_error(message.as_bytes())
}
fn text(value: &str) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        value.as_ptr(),
        value.len() as u32,
    ) as i64)
}
fn field(object: f64, index: u32) -> f64 {
    f64::from_bits(
        js_object_get_field(
            (object.to_bits() & POINTER_MASK) as *const ObjectHeader,
            index,
        )
        .bits(),
    )
}
fn set_field(object: f64, index: u32, value: f64) {
    js_object_set_field(
        (object.to_bits() & POINTER_MASK) as *mut ObjectHeader,
        index,
        JSValue::from_bits(value.to_bits()),
    );
}
fn has_class(value: f64, class_id: u32) -> bool {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return false;
    }
    let addr = (value.to_bits() & POINTER_MASK) as usize;
    unsafe {
        crate::value::addr_class::try_read_gc_header(addr)
            .is_some_and(|h| h.obj_type == crate::gc::GC_TYPE_OBJECT)
            && (*(addr as *const ObjectHeader)).class_id == class_id
    }
}
fn can_be_held_weakly(value: f64) -> bool {
    crate::gc::host_weak_key_is_valid(value.to_bits())
}
fn array_raw(value: f64) -> *mut crate::array::ArrayHeader {
    (value.to_bits() & POINTER_MASK) as *mut crate::array::ArrayHeader
}
fn array_value(raw: *mut crate::array::ArrayHeader) -> f64 {
    f64::from_bits(JSValue::array_ptr(raw).bits())
}
/// V8's rendering of an invalid token: `Invalid unregisterToken ('5')`.
fn invalid_token(token: f64) -> ! {
    let shown = if unsafe { crate::symbol::js_is_symbol(token) } != 0 {
        "Symbol()".to_string()
    } else {
        crate::string::string_as_str(crate::builtins::js_string_coerce(token)).to_string()
    };
    type_error(&format!("Invalid unregisterToken ('{shown}')"))
}

/// Append `index` to the cell-index array stored for `key` in `owner`'s weak
/// storage, creating the entry (and growing the storage) as needed.
fn storage_append(owner: f64, key: f64, index: f64) {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let key = scope.root_nanbox_f64(key);
    crate::weakref::read_barrier::weak_read_barrier(key.get_nanbox_u64());
    unsafe {
        let object = (owner.get_nanbox_u64() & POINTER_MASK) as *mut ObjectHeader;
        let storage = crate::weakref::storage::owned_storage(object);
        if !storage.is_null() {
            if let Some((_, entry)) = (*storage).find(key.get_nanbox_u64()) {
                let list = scope.root_raw_mut_ptr(array_raw(f64::from_bits((*entry).value)));
                list.set_raw_mut_ptr(crate::array::js_array_push_f64(
                    list.get_raw_mut_ptr(),
                    index,
                ));
                // The push may have reallocated the list: store it back.
                let object = (owner.get_nanbox_u64() & POINTER_MASK) as *mut ObjectHeader;
                let storage = crate::weakref::storage::owned_storage(object);
                let (_, entry) = (*storage)
                    .find(key.get_nanbox_u64())
                    .expect("entry survives push");
                let bits = array_value(list.get_raw_mut_ptr()).to_bits();
                crate::weakref::read_barrier::weak_read_barrier(bits);
                (*entry).value = bits;
                (*storage).remember(entry);
                return;
            }
        }
        let list = scope.root_raw_mut_ptr(crate::array::js_array_alloc(1));
        list.set_raw_mut_ptr(crate::array::js_array_push_f64(
            list.get_raw_mut_ptr(),
            index,
        ));
        let mut storage = crate::weakref::storage::owned_storage(
            (owner.get_nanbox_u64() & POINTER_MASK) as *mut ObjectHeader,
        );
        if storage.is_null() || (*storage).full() {
            storage = crate::weakref::storage::grow(owner);
        }
        let bits = array_value(list.get_raw_mut_ptr()).to_bits();
        crate::weakref::read_barrier::weak_read_barrier(bits);
        (*storage).insert(key.get_nanbox_u64(), bits);
    }
}

/// The cell indices stored for `key`, removing the entry (unregister).
fn storage_take(owner: f64, key: f64) -> Option<f64> {
    unsafe {
        let object = (owner.to_bits() & POINTER_MASK) as *mut ObjectHeader;
        let storage = crate::weakref::storage::owned_storage(object);
        if storage.is_null() {
            return None;
        }
        let (slot, entry) = (*storage).find(key.to_bits())?;
        let value = f64::from_bits((*entry).value);
        (*storage).remove(slot);
        Some(value)
    }
}

/// `new FinalizationRegistry(cleanupCallback)` after the host resolved the
/// prototype from NewTarget and checked IsCallable(cleanupCallback).
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_finalization_registry_new_v1(
    prototype: u64,
    cleanup: u64,
) -> HostObjectResult {
    let scope = RuntimeHandleScope::new();
    let prototype = scope.root_nanbox_u64(prototype);
    let cleanup = scope.root_nanbox_u64(cleanup);
    completion(protected(|| {
        assert!(crate::gc::host_active());
        if !crate::object::value_is_callable(cleanup.get_nanbox_f64()) {
            type_error("FinalizationRegistry: cleanup must be callable");
        }
        let registry = scope.root_raw_mut_ptr(js_object_alloc(
            FINALIZATION_REGISTRY_CLASS_ID,
            REGISTRY_FIELDS,
        ));
        crate::object::shaped_symbols::define_internal_slots(&registry, &REGISTRY_SLOTS);
        crate::object::prototype_chain::object_set_static_prototype(
            registry.get_raw_mut_ptr::<ObjectHeader>() as usize,
            prototype.get_nanbox_u64(),
        );
        let cells = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
        let tokens = scope.root_raw_mut_ptr(js_object_alloc(TOKEN_TABLE_CLASS_ID, 0));
        let value =
            crate::value::js_nanbox_pointer(registry.get_raw_mut_ptr::<ObjectHeader>() as i64);
        set_field(value, F_CLEANUP, cleanup.get_nanbox_f64());
        set_field(value, F_CELLS, array_value(cells.get_raw_mut_ptr()));
        set_field(
            value,
            F_TOKENS,
            crate::value::js_nanbox_pointer(tokens.get_raw_mut_ptr::<ObjectHeader>() as i64),
        );
        crate::value::js_nanbox_pointer(registry.get_raw_mut_ptr::<ObjectHeader>() as i64)
    }))
}

fn require_registry(this: f64, method: &str) {
    if !has_class(this, FINALIZATION_REGISTRY_CLASS_ID) {
        type_error(&format!(
            "Method FinalizationRegistry.prototype.{method} called on incompatible receiver {}",
            crate::string::string_as_str(crate::builtins::js_string_coerce(this))
        ));
    }
}

/// FinalizationRegistry.prototype.register(target, heldValue, unregisterToken).
/// Named apart from the other runtime `register` functions: the identity audit
/// (perry-runtime-manifest realm_identity_audit) follows calls by name, and a bare
/// `register` made every `X::new -> .register(..)` path look like it reached this
/// SameValue check.
fn finalization_registry_register(this: f64, target: f64, held: f64, token: f64) -> f64 {
    require_registry(this, "register");
    if !can_be_held_weakly(target) {
        type_error("FinalizationRegistry.prototype.register: invalid target");
    }
    if crate::value::js_jsvalue_same_value_zero(target, held) != 0 {
        type_error("FinalizationRegistry.prototype.register: target and holdings must not be same");
    }
    let has_token = token.to_bits() != TAG_UNDEFINED;
    if has_token && !can_be_held_weakly(token) {
        invalid_token(token);
    }
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let target = scope.root_nanbox_f64(target);
    let held = scope.root_nanbox_f64(held);
    let token = scope.root_nanbox_f64(token);
    let cells = scope.root_raw_mut_ptr(array_raw(field(this.get_nanbox_f64(), F_CELLS)));
    let index = crate::array::js_array_length(cells.get_raw_mut_ptr()) as f64 / 2.0;
    cells.set_raw_mut_ptr(crate::array::js_array_push_f64(
        cells.get_raw_mut_ptr(),
        held.get_nanbox_f64(),
    ));
    cells.set_raw_mut_ptr(crate::array::js_array_push_f64(
        cells.get_raw_mut_ptr(),
        CELL_LIVE,
    ));
    set_field(
        this.get_nanbox_f64(),
        F_CELLS,
        array_value(cells.get_raw_mut_ptr()),
    );
    storage_append(this.get_nanbox_f64(), target.get_nanbox_f64(), index);
    if has_token {
        let tokens = field(this.get_nanbox_f64(), F_TOKENS);
        storage_append(tokens, token.get_nanbox_f64(), index);
    }
    undefined()
}

/// FinalizationRegistry.prototype.unregister(unregisterToken).
fn finalization_registry_unregister(this: f64, token: f64) -> f64 {
    require_registry(this, "unregister");
    if !can_be_held_weakly(token) {
        invalid_token(token);
    }
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let Some(list) = storage_take(field(this.get_nanbox_f64(), F_TOKENS), token) else {
        return f64::from_bits(TAG_FALSE);
    };
    let list = array_raw(list);
    let cells = array_raw(field(this.get_nanbox_f64(), F_CELLS));
    let mut removed = false;
    for i in 0..crate::array::js_array_length(list) {
        let index = crate::array::js_array_get_f64(list, i) as u32;
        let state = crate::array::js_array_get_f64(cells, index * 2 + 1);
        if state == CELL_LIVE {
            crate::array::js_array_set_f64(cells, index * 2, undefined());
            crate::array::js_array_set_f64(cells, index * 2 + 1, CELL_DONE);
            removed = true;
        }
    }
    f64::from_bits(if removed { TAG_TRUE } else { TAG_FALSE })
}

/// The holdings of every live cell whose target the collector has cleared,
/// as an array, marking those cells empty (CleanupFinalizationRegistry's
/// cell selection). The host calls [[CleanupCallback]] with each.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_finalization_registry_take_cleared_v1(
    registry: u64,
) -> HostObjectResult {
    let scope = RuntimeHandleScope::new();
    let registry = scope.root_nanbox_u64(registry);
    completion(protected(|| {
        let r = registry.get_nanbox_f64();
        assert!(has_class(r, FINALIZATION_REGISTRY_CLASS_ID));
        let cells = array_raw(field(r, F_CELLS));
        let count = crate::array::js_array_length(cells) / 2;
        // Cells still named by a live target's entry.
        let mut referenced = vec![false; count as usize];
        unsafe {
            let storage = crate::weakref::storage::owned_storage(
                (r.to_bits() & POINTER_MASK) as *const ObjectHeader,
            );
            if !storage.is_null() {
                for slot in 0..(*storage).len {
                    let entry = (*storage).entries().add(slot as usize);
                    if (*entry).key == TAG_UNDEFINED {
                        continue;
                    }
                    let list = array_raw(f64::from_bits((*entry).value));
                    for i in 0..crate::array::js_array_length(list) {
                        let index = crate::array::js_array_get_f64(list, i) as usize;
                        if index < referenced.len() {
                            referenced[index] = true;
                        }
                    }
                }
            }
        }
        let out = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
        for index in 0..count {
            let cells = array_raw(field(registry.get_nanbox_f64(), F_CELLS));
            let state = crate::array::js_array_get_f64(cells, index * 2 + 1);
            if state != CELL_LIVE || referenced[index as usize] {
                continue;
            }
            let held = crate::array::js_array_get_f64(cells, index * 2);
            crate::array::js_array_set_f64(cells, index * 2, undefined());
            crate::array::js_array_set_f64(cells, index * 2 + 1, CELL_DONE);
            out.set_raw_mut_ptr(crate::array::js_array_push_f64(out.get_raw_mut_ptr(), held));
        }
        array_value(out.get_raw_mut_ptr())
    }))
}

/// [[CleanupCallback]] of a registry.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_finalization_registry_cleanup_v1(registry: u64) -> u64 {
    let r = f64::from_bits(registry);
    assert!(has_class(r, FINALIZATION_REGISTRY_CLASS_ID));
    field(r, F_CLEANUP).to_bits()
}

extern "C" fn register_thunk(
    _c: *const ClosureHeader,
    this: JsThis,
    target: f64,
    held: f64,
    token: f64,
) -> f64 {
    finalization_registry_register(this.as_f64(), target, held, token)
}
extern "C" fn unregister_thunk(_c: *const ClosureHeader, this: JsThis, token: f64) -> f64 {
    finalization_registry_unregister(this.as_f64(), token)
}
fn methods() -> [(&'static str, &'static JsFunctionInfo, u32); 2] {
    unsafe {
        [
            ("register", &*crate::fn_info!(register_thunk, 3; with_declared(3), with_length(2), with_flags(FLAGS)), 2),
            ("unregister", &*crate::fn_info!(unregister_thunk, 1; with_declared(1), with_flags(FLAGS)), 1),
        ]
    }
}
pub(crate) fn is_method_info(info: &JsFunctionInfo) -> bool {
    methods().iter().any(|entry| std::ptr::eq(entry.1, info))
}

/// Populate %FinalizationRegistry.prototype%: register, unregister and
/// @@toStringTag (`constructor` is installed with the constructor).
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_finalization_registry_install_v1(
    prototype: u64,
    function_proto: u64,
) -> HostObjectResult {
    let scope = RuntimeHandleScope::new();
    let prototype = scope.root_nanbox_u64(prototype);
    let function = scope.root_nanbox_u64(function_proto);
    completion(protected(|| {
        for (name, info, length) in methods() {
            let method = scope.root_nanbox_f64(factory_function(
                name,
                info,
                length,
                false,
                function.get_nanbox_u64(),
            ));
            define_data(
                prototype.get_nanbox_u64(),
                name,
                method.get_nanbox_u64(),
                true,
                false,
                true,
            );
        }
        let tag = scope.root_nanbox_f64(text("FinalizationRegistry"));
        let descriptor = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
        let bits =
            crate::value::js_nanbox_pointer(descriptor.get_raw_mut_ptr::<ObjectHeader>() as i64)
                .to_bits();
        for (name, value) in [
            ("value", tag.get_nanbox_u64()),
            ("writable", TAG_FALSE),
            ("enumerable", TAG_FALSE),
            ("configurable", TAG_TRUE),
        ] {
            define_data(bits, name, value, true, true, true);
        }
        crate::object::js_object_define_property(
            prototype.get_nanbox_f64(),
            crate::value::js_nanbox_pointer(crate::symbol::well_known_symbol("toStringTag") as i64),
            f64::from_bits(bits),
        );
        undefined()
    }))
}
