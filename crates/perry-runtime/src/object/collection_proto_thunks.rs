//! Collection prototype-method thunks (#3662).
//!
//! `Set.prototype.add` & friends are reachable as plain values (e.g.
//! `Set.prototype.add.call(x, v)`, `Reflect.apply`, method extraction). The
//! fast path `s.add(v)` is lowered directly to `js_set_add` by codegen and
//! never touches these thunks, so they only fire on the reflective path. Per spec
//! these methods must perform a `this` brand check and
//! throw a `TypeError` when called on an incompatible receiver. The thunks
//! below take the receiver as `this` (set by the `.call`/`.apply`
//! dispatch), brand-check it, throw on mismatch, and otherwise dispatch to the
//! real runtime helper, so reflective collection calls work.
//!
//! Installed onto each collection's `.prototype` by
//! `global_this::populate_builtin_prototype_methods`.

use super::*;

// CTEVAL: adding to the receiver Set is a value of its operands.
crate::cteval!(pure: Set.prototype.add);

crate::perry_thread_local! {
    static BUILTIN_MAP_SET_VALUE_BITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static BUILTIN_SET_ADD_VALUE_BITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub(crate) fn scan_builtin_collection_method_roots_mut(
    visitor: &mut crate::gc::RuntimeRootVisitor<'_>,
) {
    for slot in [
        BUILTIN_MAP_SET_VALUE_BITS.erase(),
        BUILTIN_SET_ADD_VALUE_BITS.erase(),
    ] {
        slot.with(|slot| {
            let mut bits = slot.get();
            let mut ptr = bits as usize;
            if visitor.visit_usize_slot(&mut ptr) {
                bits = ptr as u64;
                slot.set(bits);
            }
        });
    }
}

pub(crate) fn is_builtin_map_set_value(value: f64) -> bool {
    is_remembered_builtin_collection_method(value, &BUILTIN_MAP_SET_VALUE_BITS)
}

pub(crate) fn is_builtin_set_add_value(value: f64) -> bool {
    is_remembered_builtin_collection_method(value, &BUILTIN_SET_ADD_VALUE_BITS)
}

fn is_remembered_builtin_collection_method<R: crate::tls_hot::HotResolve>(
    value: f64,
    cell: &'static crate::tls_hot::HotKey<std::cell::Cell<u64>, R>,
) -> bool {
    let ptr = normalized_collection_method_ptr(value);
    ptr != 0 && cell.with(|remembered| remembered.get() == ptr)
}

fn remember_builtin_collection_method<R: crate::tls_hot::HotResolve>(
    proto_obj: *mut ObjectHeader,
    method_name: &str,
    value: f64,
    cell: &'static crate::tls_hot::HotKey<std::cell::Cell<u64>, R>,
) {
    let value = installed_collection_method_value(proto_obj, method_name).unwrap_or(value);
    let ptr = normalized_collection_method_ptr(value);
    cell.with(|remembered| remembered.set(ptr));
}

fn normalized_collection_method_ptr(value: f64) -> u64 {
    (crate::value::js_nanbox_get_pointer(value) as u64) & !0x7
}

fn installed_collection_method_value(
    proto_obj: *mut ObjectHeader,
    method_name: &str,
) -> Option<f64> {
    if proto_obj.is_null() {
        return None;
    }
    let key = crate::string::js_string_from_bytes(method_name.as_ptr(), method_name.len() as u32);
    unsafe {
        super::own_data_field_by_name(proto_obj, key).map(|value| f64::from_bits(value.bits()))
    }
}

/// Resolve a collection prototype method to the SAME brand-checking thunk value
/// installed on `<Builtin>.prototype`. Used so reading a method off an *instance*
/// (`const m = s.forEach`) yields the identical function object as
/// `Set.prototype.forEach` — which (a) makes `m === Set.prototype.forEach` hold
/// and (b) routes `m.call(badReceiver)` through the brand check that throws a
/// `TypeError` on an incompatible `this`. A closure pre-bound to the instance would
/// keep the bound Set and skip the check (test262
/// `Set/prototype/forEach/this-not-object-throw-*`, and the Map/Set families).
///
/// `builtin_name` is one of `Map`/`Set`/`WeakMap`/`WeakSet`. Returns `None` for
/// unknown names/methods so callers fall back to their existing path.
pub(crate) fn collection_proto_method_value(builtin_name: &str, method_name: &str) -> Option<f64> {
    let proto = super::global_this::builtin_prototype_value(builtin_name);
    if proto.to_bits() == crate::value::TAG_UNDEFINED {
        return None;
    }
    let proto_ptr = crate::value::js_nanbox_get_pointer(proto) as *mut ObjectHeader;
    installed_collection_method_value(proto_ptr, method_name)
        .filter(|v| v.to_bits() != crate::value::TAG_UNDEFINED)
}

pub(crate) mod set_methods;

/// Install the brand-checking `.prototype` methods for the collection named
/// `builtin_name` (`Map`/`Set`/`WeakMap`/`WeakSet`). Returns `true` when
/// `builtin_name` is one of those collections (the caller then adds its
/// `Symbol.toStringTag`) and `false` otherwise. Lives here rather
/// than inline in `global_this::populate_builtin_prototype_methods` to keep
/// that file under the 2000-line size gate. #3662.
#[optimize(size)]
pub(crate) fn install_collection_proto_methods(
    builtin_name: &str,
    proto_obj: *mut ObjectHeader,
) -> bool {
    use super::global_this::install_proto_method as ipm;
    use super::layout_desc::DeclFill;
    match builtin_name {
        "Map" => {
            use crate::object::runtime_layouts::{MAP_PROTOTYPE as L, map_proto_pos as p};
            // R-DECL-FILL: born on its declared layout, filled slot by slot.
            // SAFETY: the Map prototype newborn, on `MAP_PROTOTYPE` (abort else).
            let f = CollectionFill(unsafe { DeclFill::of(proto_obj, L::desc(), L::WORD) });
            // #4099: every member has its own declared slot (the accessor's
            // holds its pair), so no install can disturb another's.
            fill_collection_size_getter(
                f,
                p::SIZE,
                crate::fn_info!(#[realm("Map.prototype.size.<get>", effects = { returns(prim(num)) })] export crate::object::collection_proto_thunks::map_proto_size_getter_thunk, 0; with_name("get size"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
            );
            f.method(
                p::CLEAR,
                "clear",
                crate::fn_info!(#[realm(Map.prototype.clear)] export crate::object::collection_proto_thunks::map_proto_clear_thunk, 1; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
            f.method(
                p::DELETE,
                "delete",
                crate::fn_info!(#[realm(Map.prototype.delete)] export crate::object::collection_proto_thunks::map_proto_delete_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            let entries_value = f.method(
                p::ENTRIES,
                "entries",
                crate::fn_info!(#[realm(Map.prototype.entries)] export crate::object::collection_proto_thunks::map_proto_entries_thunk, 1; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
            f.method(
                p::FOR_EACH,
                "forEach",
                crate::fn_info!(#[realm(Map.prototype.forEach)] export crate::object::collection_proto_thunks::map_proto_foreach_thunk, 2; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            f.method(
                p::GET,
                "get",
                crate::fn_info!(#[realm(Map.prototype.get)] export crate::object::collection_proto_thunks::map_proto_get_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            f.method(
                p::HAS,
                "has",
                crate::fn_info!(#[realm(Map.prototype.has)] export crate::object::collection_proto_thunks::map_proto_has_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            f.method(
                p::KEYS,
                "keys",
                crate::fn_info!(#[realm(Map.prototype.keys)] export crate::object::collection_proto_thunks::map_proto_keys_thunk, 1; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
            let set_value = f.method(
                p::SET,
                "set",
                crate::fn_info!(#[realm(Map.prototype.set)] export crate::object::collection_proto_thunks::map_proto_set_thunk, 2; with_declared(2), with_flags(crate::closure::FN_BUILTIN)),
                2,
            );
            f.method(
                p::VALUES,
                "values",
                crate::fn_info!(#[realm(Map.prototype.values)] export crate::object::collection_proto_thunks::map_proto_values_thunk, 1; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
            f.method(
                p::GET_OR_INSERT,
                "getOrInsert",
                crate::fn_info!(#[realm(Map.prototype.getOrInsert)] export crate::object::collection_proto_thunks::map_proto_get_or_insert_thunk, 2; with_declared(2), with_flags(crate::closure::FN_BUILTIN)),
                2,
            );
            f.method(
                p::GET_OR_INSERT_COMPUTED,
                "getOrInsertComputed",
                crate::fn_info!(#[realm(Map.prototype.getOrInsertComputed)] export crate::object::collection_proto_thunks::map_proto_get_or_insert_computed_thunk, 2; with_declared(2), with_flags(crate::closure::FN_BUILTIN)),
                2,
            );
            // `@@iterator` is `entries` itself (ECMA-262 §24.1.3.12).
            f.value(p::ITERATOR, entries_value);
            f.value(p::TO_STRING_TAG, to_string_tag_value("Map"));
            remember_builtin_collection_method(
                proto_obj,
                "set",
                set_value,
                &BUILTIN_MAP_SET_VALUE_BITS,
            );
        }
        "Set" => {
            use crate::object::runtime_layouts::{SET_PROTOTYPE as L, set_proto_pos as p};
            // R-DECL-FILL: born on its declared layout, filled slot by slot.
            // SAFETY: the Set prototype newborn, on `SET_PROTOTYPE` (abort else).
            let f = CollectionFill(unsafe { DeclFill::of(proto_obj, L::desc(), L::WORD) });
            fill_collection_size_getter(
                f,
                p::SIZE,
                crate::fn_info!(#[realm("Set.prototype.size.<get>", effects = { returns(prim(num)) })] export crate::object::collection_proto_thunks::set_proto_size_getter_thunk, 0; with_name("get size"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
            );
            let add_value = f.method(
                p::ADD,
                "add",
                crate::fn_info!(#[realm(Set.prototype.add)] export crate::object::collection_proto_thunks::set_proto_add_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            f.method(
                p::CLEAR,
                "clear",
                crate::fn_info!(#[realm(Set.prototype.clear)] export crate::object::collection_proto_thunks::set_proto_clear_thunk, 1; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
            f.method(
                p::DELETE,
                "delete",
                crate::fn_info!(#[realm(Set.prototype.delete)] export crate::object::collection_proto_thunks::set_proto_delete_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            f.method(
                p::ENTRIES,
                "entries",
                crate::fn_info!(#[realm(Set.prototype.entries)] export crate::object::collection_proto_thunks::set_proto_entries_thunk, 1; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
            f.method(
                p::FOR_EACH,
                "forEach",
                crate::fn_info!(#[realm(Set.prototype.forEach)] export crate::object::collection_proto_thunks::set_proto_foreach_thunk, 2; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            f.method(
                p::HAS,
                "has",
                crate::fn_info!(#[realm(Set.prototype.has)] export crate::object::collection_proto_thunks::set_proto_has_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            let values_value = f.method(
                p::VALUES,
                "values",
                crate::fn_info!(#[realm(Set.prototype.values, alias = Set.prototype.keys)] export crate::object::collection_proto_thunks::set_proto_values_thunk, 1; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
            // ECMA-262 specifies `keys` and `@@iterator` as the same function
            // object as `values` (§24.2.4.8, §24.2.4.18), not merely
            // functions with equivalent behavior.
            f.value(p::KEYS, values_value);
            f.value(p::ITERATOR, values_value);
            for (i, (name, info, captures_proto)) in set_methods::methods().into_iter().enumerate()
            {
                let method = super::global_this::create_builtin_rest_method(
                    name,
                    info,
                    1,
                    u32::from(captures_proto),
                );
                if !method.is_null() && captures_proto {
                    crate::closure::js_closure_set_capture_f64(
                        method,
                        0,
                        crate::value::js_nanbox_pointer(proto_obj as i64),
                    );
                }
                f.value(p::UNION + i as u32, method_value(method));
            }
            f.value(p::TO_STRING_TAG, to_string_tag_value("Set"));
            remember_builtin_collection_method(
                proto_obj,
                "add",
                add_value,
                &BUILTIN_SET_ADD_VALUE_BITS,
            );
        }
        "WeakMap" => {
            ipm(
                proto_obj,
                "delete",
                crate::fn_info!(#[realm(WeakMap.prototype.delete)] export crate::object::collection_proto_thunks::weakmap_proto_delete_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            ipm(
                proto_obj,
                "get",
                crate::fn_info!(#[realm(WeakMap.prototype.get)] export crate::object::collection_proto_thunks::weakmap_proto_get_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            ipm(
                proto_obj,
                "has",
                crate::fn_info!(#[realm(WeakMap.prototype.has)] export crate::object::collection_proto_thunks::weakmap_proto_has_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            ipm(
                proto_obj,
                "set",
                crate::fn_info!(#[realm(WeakMap.prototype.set)] export crate::object::collection_proto_thunks::weakmap_proto_set_thunk, 2; with_declared(2), with_flags(crate::closure::FN_BUILTIN)),
                2,
            );
            ipm(
                proto_obj,
                "getOrInsert",
                crate::fn_info!(#[realm(WeakMap.prototype.getOrInsert)] export crate::object::collection_proto_thunks::weakmap_proto_get_or_insert_thunk, 2; with_declared(2), with_flags(crate::closure::FN_BUILTIN)),
                2,
            );
            ipm(
                proto_obj,
                "getOrInsertComputed",
                crate::fn_info!(#[realm(WeakMap.prototype.getOrInsertComputed)] export crate::object::collection_proto_thunks::weakmap_proto_get_or_insert_computed_thunk, 2; with_declared(2), with_flags(crate::closure::FN_BUILTIN)),
                2,
            );
        }
        "WeakSet" => {
            ipm(
                proto_obj,
                "add",
                crate::fn_info!(#[realm(WeakSet.prototype.add)] export crate::object::collection_proto_thunks::weakset_proto_add_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            ipm(
                proto_obj,
                "delete",
                crate::fn_info!(#[realm(WeakSet.prototype.delete)] export crate::object::collection_proto_thunks::weakset_proto_delete_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            ipm(
                proto_obj,
                "has",
                crate::fn_info!(#[realm(WeakSet.prototype.has)] export crate::object::collection_proto_thunks::weakset_proto_has_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
        }
        _ => return false,
    }
    true
}

/// R-DECL-FILL member stores of a collection prototype on its declared
/// layout: each member is one store into its declared slot, whose key and
/// attribute entry the layout already holds.
#[derive(Clone, Copy)]
struct CollectionFill(super::layout_desc::DeclFill);

impl CollectionFill {
    /// Create builtin method `name` and fill it into position `pos`.
    fn method(
        self,
        pos: u32,
        name: &str,
        info: *const crate::closure::JsFunctionInfo,
        arity: u32,
    ) -> f64 {
        let value = method_value(super::global_this::create_builtin_method(name, info, arity));
        self.value(pos, value);
        value
    }

    fn value(self, pos: u32, value: f64) {
        // SAFETY: `pos` is a named position of this fill's layout, filled
        // once, inside the birth's no-move window.
        unsafe { self.0.fill(pos, value) };
    }
}

fn method_value(closure: *mut crate::closure::ClosureHeader) -> f64 {
    if closure.is_null() {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    } else {
        crate::value::js_nanbox_pointer(closure as i64)
    }
}

/// `C.prototype[@@toStringTag]`'s value (#3664): the layout entry already
/// says `{ writable: false, enumerable: false, configurable: true }`.
fn to_string_tag_value(tag: &str) -> f64 {
    let tag_str = crate::string::js_string_from_bytes(tag.as_ptr(), tag.len() as u32);
    f64::from_bits(crate::js_nanbox_string(tag_str as i64).to_bits())
}

/// Fill the `size` accessor (getter only): its slot holds the accessor pair,
/// as every accessor key's slot does (charter step 3).
fn fill_collection_size_getter(
    f: CollectionFill,
    pos: u32,
    info: *const crate::closure::JsFunctionInfo,
) {
    unsafe {
        let _no_move = crate::gc::GcSuppressScope::new();
        let closure = crate::closure::js_closure_alloc(info, 0);
        if closure.is_null() {
            return;
        }
        super::native_module::set_bound_native_closure_name(closure, "get size");
        super::native_module::set_builtin_closure_length(closure as usize, 0);
        super::set_builtin_property_attrs(
            closure as usize,
            "name".to_string(),
            super::PropertyAttrs::new(false, false, true),
        );
        super::set_builtin_property_attrs(
            closure as usize,
            "length".to_string(),
            super::PropertyAttrs::new(false, false, true),
        );
        let pair = super::accessor_pair::pair_from(&super::AccessorDescriptor {
            get: crate::value::js_nanbox_pointer(closure as i64).to_bits(),
            set: 0,
        });
        let pair = super::accessor_pair::pair_new(pair);
        f.value(pos, crate::value::js_nanbox_pointer(pair as i64));
    }
}

/// Owned UTF-8 copy of a heap `StringHeader`'s bytes.
fn string_header_owned(sp: *const crate::string::StringHeader) -> String {
    if sp.is_null() {
        return String::new();
    }
    unsafe {
        let bytes = (sp as *const u8).add(std::mem::size_of::<crate::string::StringHeader>());
        let len = (*sp).byte_len as usize;
        std::str::from_utf8(std::slice::from_raw_parts(bytes, len))
            .unwrap_or("")
            .to_string()
    }
}

/// Render the brand-check receiver the way V8's `NoSideEffectsToString` does —
/// node APPENDS it to the incompatible-receiver TypeError (`Method
/// Set.prototype.add called on incompatible receiver #<Object>` /
/// `... receiver undefined` / `... receiver [object Array]`), and #6658's
/// parity fixtures assert the full message. V8 never CALLS a potentially
/// side-effecting user `toString` here: primitives print their ToString
/// (`undefined`, `null`, `5.5`, the raw string chars, `Symbol(desc)`, bigint
/// digits); objects whose `toString` is the default `Object.prototype.toString`
/// print `#<CtorName>` (`#<Object>`, `#<Set>`, `#<Map>`, `#<Promise>`,
/// `#<Foo>`); objects that override it (Array, Date, RegExp, an own user
/// `toString`) print the `Object.prototype.toString` tag instead; errors print
/// `Name: message`. node prints a function receiver's SOURCE — perry keeps no
/// source, so the native-code form is the closest stable rendering.
/// Unclassifiable heap values fall back to `#<Object>`.
pub(crate) fn render_incompatible_receiver(bits: u64) -> String {
    use crate::value::JSValue;
    let value = f64::from_bits(bits);
    let jv = JSValue::from_bits(bits);
    if !jv.is_pointer() {
        // undefined / null / bool / number / bigint / heap+SSO string: plain
        // side-effect-free ToString.
        return string_header_owned(crate::value::js_jsvalue_to_string(value));
    }
    let ptr = (bits & crate::value::POINTER_MASK) as usize;
    if crate::symbol::is_registered_symbol(ptr) {
        // "Symbol(desc)" — Symbol.prototype.toString is side-effect free.
        return string_header_owned(unsafe { crate::symbol::js_symbol_to_string(value) }
            as *const crate::string::StringHeader);
    }
    if crate::set::is_registered_set(ptr) {
        return "#<Set>".to_string();
    }
    if crate::map::is_registered_map(ptr) {
        return "#<Map>".to_string();
    }
    match crate::object::weak_class_id_from_receiver(value) {
        Some(crate::weakref::CLASS_ID_WEAKSET) => return "#<WeakSet>".to_string(),
        Some(crate::weakref::CLASS_ID_WEAKMAP) => return "#<WeakMap>".to_string(),
        _ => {}
    }
    if crate::date::is_registered_date_bits(bits) {
        return "[object Date]".to_string();
    }
    if crate::regex::regexp_data_of(crate::value::js_nanbox_pointer((ptr) as i64)).is_some() {
        return "[object RegExp]".to_string();
    }
    if let Some(kind) = crate::typedarray_hook_slots::lookup_typed_array_kind(ptr) {
        // `%TypedArray%.prototype.toString` is Array's, so the tag is printed.
        let name = crate::typedarray_hook_slots::name_for_kind(kind);
        return format!("[object {name}]");
    }
    if crate::buffer::is_registered_buffer(ptr) {
        return if crate::buffer::is_non_indexed_buffer_view(ptr) {
            format!("#<{}>", crate::object::view_kind_name(ptr))
        } else {
            "[object Uint8Array]".to_string()
        };
    }
    // Heap-header classification — only a real heap pointer above the
    // synthetic handle band may be dereferenced (mirrors `as_real_array`).
    if crate::value::addr_class::is_above_handle_band(ptr)
        && crate::object::is_valid_obj_ptr(ptr as *const u8)
    {
        let obj_type = unsafe {
            (*((ptr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader))
                .obj_type
        };
        match obj_type {
            crate::gc_array_type_pat!() | crate::gc::GC_TYPE_LAZY_ARRAY => {
                return "[object Array]".to_string();
            }
            crate::gc::GC_TYPE_PROMISE => return "#<Promise>".to_string(),
            crate::gc::GC_TYPE_ERROR => {
                let err = ptr as *mut crate::error::ErrorHeader;
                let name = string_header_owned(crate::error::js_error_get_name(err));
                let message = string_header_owned(crate::error::js_error_get_message(err));
                return if message.is_empty() {
                    name
                } else {
                    format!("{name}: {message}")
                };
            }
            crate::gc::GC_TYPE_CLOSURE => {
                return "function () { [native code] }".to_string();
            }
            crate::gc_object_type_pat!() => {
                // An OWN user `toString` overrides the default — V8 refuses to
                // call it and falls back to the Object.prototype.toString tag.
                // js_string_from_bytes allocates and can trigger a GC that
                // relocates the receiver: root it and re-derive the pointer
                // through the (rewritten) handle after the allocation.
                let scope = crate::gc::RuntimeHandleScope::new();
                let handle = scope.root_nanbox_f64(f64::from_bits(bits));
                let key = crate::string::js_string_from_bytes(b"toString".as_ptr(), 8);
                let obj = crate::value::JSValue::from_bits(handle.get_nanbox_f64().to_bits())
                    .as_pointer::<u8>() as *mut ObjectHeader;
                // V8 compares the function: `Object.prototype.toString` put back
                // on an object or a class is no override.
                let overrides = |value: u64| {
                    let value = JSValue::from_bits(value);
                    !value.is_pointer()
                        || crate::closure::get_valid_func_ptr(value.as_pointer())
                            != super::global_this::object_prototype_to_string_thunk as *const u8
                };
                let own = unsafe { super::own_data_field_by_name(obj, key) };
                if own.is_some_and(|value| overrides(value.bits())) {
                    return "[object Object]".to_string();
                }
                // The name of the class, for its prototype object as well.
                let cid = crate::object::object_member_class_id(obj);
                if cid != 0 {
                    if let Some(name) = crate::object::class_name_for_id(cid) {
                        if !name.is_empty() {
                            let mut classes = std::iter::successors(Some(cid), |&id| {
                                get_parent_class_id(id)
                                    .filter(|&parent| parent != 0 && parent != id)
                            });
                            let inherited = classes.find_map(|id| {
                                super::native_module::class_own_data_value(id, b"toString")
                            });
                            if own.is_none() && inherited.is_some_and(overrides) {
                                return "[object Object]".to_string();
                            }
                            return format!("#<{name}>");
                        }
                    }
                }
                return "#<Object>".to_string();
            }
            _ => {}
        }
    }
    "#<Object>".to_string()
}

/// Throw `TypeError: Method <proto>.<method> called on incompatible receiver
/// <receiver>`. Matches V8/node's wording INCLUDING the appended receiver
/// rendering (#6658 asserts the full message; Test262's brand-check tests
/// assert only the error *type*). Never returns.
pub(crate) fn throw_incompatible_receiver(proto: &str, method: &str, receiver_bits: u64) -> ! {
    let msg = format!(
        "Method {proto}.{method} called on incompatible receiver {}",
        render_incompatible_receiver(receiver_bits)
    );
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(s))
}

#[inline]
fn set_receiver_or_throw(this: crate::closure::JsThis, method: &str) -> *mut crate::set::SetHeader {
    let bits = this.bits();
    let set = crate::set::set_ptr_from_receiver_bits(bits).or_else(|| {
        match super::map_set_subclass::subclass_backing_of(f64::from_bits(bits)) {
            Some(super::map_set_subclass::CollectionBacking::Set(set)) => Some(set),
            _ => None,
        }
    });
    match set {
        Some(p) => p,
        None => throw_incompatible_receiver("Set.prototype", method, bits),
    }
}

#[inline]
fn map_receiver_or_throw(this: crate::closure::JsThis, method: &str) -> *mut crate::map::MapHeader {
    let bits = this.bits();
    let map = crate::map::map_ptr_from_receiver_bits(bits).or_else(|| {
        match super::map_set_subclass::subclass_backing_of(f64::from_bits(bits)) {
            Some(super::map_set_subclass::CollectionBacking::Map(map)) => Some(map),
            _ => None,
        }
    });
    match map {
        Some(p) => p,
        None => throw_incompatible_receiver("Map.prototype", method, bits),
    }
}

/// Read the original receiver after its brand has been checked. The
/// receiver is a value (its brand check decoded it by the tag), so it is
/// handed on as it came. The backing collection is not the receiver.
fn collection_this_value(this: crate::closure::JsThis) -> f64 {
    f64::from_bits(this.bits())
}

pub(super) extern "C" fn set_proto_add_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    v: f64,
) -> f64 {
    let set = set_receiver_or_throw(this, "add");
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(collection_this_value(this));
    crate::set::js_set_add(set, v);
    receiver.get_nanbox_f64()
}

pub(super) extern "C" fn set_proto_has_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    v: f64,
) -> f64 {
    let set = set_receiver_or_throw(this, "has");
    f64::from_bits(crate::value::JSValue::bool(crate::set::js_set_has(set, v) != 0).bits())
}

pub(super) extern "C" fn set_proto_size_getter_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let set = set_receiver_or_throw(this, "size");
    crate::set::js_set_size(set) as f64
}

pub(super) extern "C" fn set_proto_delete_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    v: f64,
) -> f64 {
    let set = set_receiver_or_throw(this, "delete");
    f64::from_bits(crate::value::JSValue::bool(crate::set::js_set_delete(set, v) != 0).bits())
}

pub(super) extern "C" fn set_proto_clear_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _v: f64,
) -> f64 {
    let set = set_receiver_or_throw(this, "clear");
    crate::set::js_set_clear(set);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

pub(super) extern "C" fn set_proto_foreach_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    cb: f64,
    this_arg: f64,
) -> f64 {
    let set = set_receiver_or_throw(this, "forEach");
    crate::set::js_set_foreach_with_collection(set, cb, this_arg, collection_this_value(this));
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

pub(super) extern "C" fn set_proto_values_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _v: f64,
) -> f64 {
    let set = set_receiver_or_throw(this, "values");
    f64::from_bits(
        crate::value::JSValue::pointer(
            crate::collection_iter_object::js_set_values_iter_obj(set) as *mut u8
        )
        .bits(),
    )
}

pub(super) extern "C" fn set_proto_entries_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _v: f64,
) -> f64 {
    let set = set_receiver_or_throw(this, "entries");
    f64::from_bits(
        crate::value::JSValue::pointer(
            crate::collection_iter_object::js_set_entries_iter_obj(set) as *mut u8
        )
        .bits(),
    )
}

pub(super) extern "C" fn map_proto_get_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    k: f64,
) -> f64 {
    let map = map_receiver_or_throw(this, "get");
    crate::map::js_map_get(map, k)
}

pub(super) extern "C" fn map_proto_set_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    k: f64,
    v: f64,
) -> f64 {
    let map = map_receiver_or_throw(this, "set");
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(collection_this_value(this));
    crate::map::js_map_set(map, k, v);
    receiver.get_nanbox_f64()
}

fn map_get_or_insert(
    this: crate::closure::JsThis,
    key: f64,
    insert: crate::collection_iter::MapInsert,
) -> f64 {
    let map = map_receiver_or_throw(this, insert.name());
    insert.validate("Map.prototype.getOrInsertComputed is not a function");
    let key = crate::map::normalize_zero(key);
    let mut slot = 0;
    let existing = crate::map::js_map_get_entry(map, key, &mut slot);
    if slot != 0 {
        return existing;
    }

    // The callback can grow the map or add this very key. Set probes again.
    let scope = crate::gc::RuntimeHandleScope::new();
    let map = scope.root_raw_mut_ptr(map);
    let key = scope.root_nanbox_f64(key);
    let value = scope.root_nanbox_f64(insert.resolve(key.get_nanbox_f64()));
    map.with_mut_ptr::<crate::map::MapHeader, _>(|map| {
        crate::map::js_map_set(map, key.get_nanbox_f64(), value.get_nanbox_f64());
    });
    value.get_nanbox_f64()
}

pub(super) extern "C" fn map_proto_get_or_insert_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    key: f64,
    value: f64,
) -> f64 {
    map_get_or_insert(this, key, crate::collection_iter::MapInsert::Value(value))
}

pub(super) extern "C" fn map_proto_get_or_insert_computed_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    key: f64,
    callback: f64,
) -> f64 {
    map_get_or_insert(
        this,
        key,
        crate::collection_iter::MapInsert::Computed(callback),
    )
}

pub(super) extern "C" fn map_proto_has_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    k: f64,
) -> f64 {
    let map = map_receiver_or_throw(this, "has");
    f64::from_bits(crate::value::JSValue::bool(crate::map::js_map_has(map, k) != 0).bits())
}

pub(super) extern "C" fn map_proto_size_getter_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let map = map_receiver_or_throw(this, "size");
    crate::map::js_map_size(map) as f64
}

pub(super) extern "C" fn map_proto_delete_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    k: f64,
) -> f64 {
    let map = map_receiver_or_throw(this, "delete");
    f64::from_bits(crate::value::JSValue::bool(crate::map::js_map_delete(map, k) != 0).bits())
}

pub(super) extern "C" fn map_proto_clear_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _v: f64,
) -> f64 {
    let map = map_receiver_or_throw(this, "clear");
    crate::map::js_map_clear(map);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

pub(super) extern "C" fn map_proto_foreach_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    cb: f64,
    this_arg: f64,
) -> f64 {
    let map = map_receiver_or_throw(this, "forEach");
    crate::map::js_map_foreach_with_collection(map, cb, this_arg, collection_this_value(this));
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

pub(super) extern "C" fn map_proto_keys_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _v: f64,
) -> f64 {
    let map = map_receiver_or_throw(this, "keys");
    f64::from_bits(
        crate::value::JSValue::pointer(
            crate::collection_iter_object::js_map_keys_iter_obj(map) as *mut u8
        )
        .bits(),
    )
}

pub(super) extern "C" fn map_proto_values_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _v: f64,
) -> f64 {
    let map = map_receiver_or_throw(this, "values");
    f64::from_bits(
        crate::value::JSValue::pointer(
            crate::collection_iter_object::js_map_values_iter_obj(map) as *mut u8
        )
        .bits(),
    )
}

pub(super) extern "C" fn map_proto_entries_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _v: f64,
) -> f64 {
    let map = map_receiver_or_throw(this, "entries");
    f64::from_bits(
        crate::value::JSValue::pointer(
            crate::collection_iter_object::js_map_entries_iter_obj(map) as *mut u8
        )
        .bits(),
    )
}

// Prototype calls and folded calls share the operation body and its proof.
// The prototype adapter only selects exact-brand rejection on proof failure.
pub(super) extern "C" fn weakset_proto_add_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    v: f64,
) -> f64 {
    crate::weakref::operations::set(
        f64::from_bits(this.bits()),
        v,
        f64::from_bits(crate::value::TAG_UNDEFINED),
        crate::weakref::operations::Receiver::Prototype(crate::weakref::CLASS_ID_WEAKSET),
    )
}

pub(super) extern "C" fn weakset_proto_has_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    v: f64,
) -> f64 {
    crate::weakref::operations::has(
        f64::from_bits(this.bits()),
        v,
        crate::weakref::operations::Receiver::Prototype(crate::weakref::CLASS_ID_WEAKSET),
    )
}

pub(super) extern "C" fn weakset_proto_delete_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    v: f64,
) -> f64 {
    crate::weakref::operations::delete(
        f64::from_bits(this.bits()),
        v,
        crate::weakref::operations::Receiver::Prototype(crate::weakref::CLASS_ID_WEAKSET),
    )
}

pub(super) extern "C" fn weakmap_proto_get_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    k: f64,
) -> f64 {
    crate::weakref::operations::get(
        f64::from_bits(this.bits()),
        k,
        crate::weakref::operations::Receiver::Prototype(crate::weakref::CLASS_ID_WEAKMAP),
    )
}

pub(super) extern "C" fn weakmap_proto_set_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    k: f64,
    v: f64,
) -> f64 {
    crate::weakref::operations::set(
        f64::from_bits(this.bits()),
        k,
        v,
        crate::weakref::operations::Receiver::Prototype(crate::weakref::CLASS_ID_WEAKMAP),
    )
}

pub(super) extern "C" fn weakmap_proto_get_or_insert_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    key: f64,
    value: f64,
) -> f64 {
    crate::weakref::operations::get_or_insert(
        collection_this_value(this),
        key,
        crate::collection_iter::MapInsert::Value(value),
    )
}

pub(super) extern "C" fn weakmap_proto_get_or_insert_computed_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    key: f64,
    callback: f64,
) -> f64 {
    crate::weakref::operations::get_or_insert(
        collection_this_value(this),
        key,
        crate::collection_iter::MapInsert::Computed(callback),
    )
}

pub(super) extern "C" fn weakmap_proto_has_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    k: f64,
) -> f64 {
    crate::weakref::operations::has(
        f64::from_bits(this.bits()),
        k,
        crate::weakref::operations::Receiver::Prototype(crate::weakref::CLASS_ID_WEAKMAP),
    )
}

pub(super) extern "C" fn weakmap_proto_delete_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    k: f64,
) -> f64 {
    crate::weakref::operations::delete(
        f64::from_bits(this.bits()),
        k,
        crate::weakref::operations::Receiver::Prototype(crate::weakref::CLASS_ID_WEAKMAP),
    )
}

/// Immutable native factory inventory. Reuses current algorithms and exact body
/// signatures; public length is independent of the padded body argument count.
#[cfg(feature = "native-host-objects")]
pub(crate) struct NativeCollectionMethod {
    pub family: u32,
    pub name: &'static str,
    pub info: &'static crate::closure::JsFunctionInfo,
    pub length: u32,
}
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_collection_methods() -> impl Iterator<Item = (NativeCollectionMethod, bool)> {
    const FLAGS: u32 =
        crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT;
    [
        NativeCollectionMethod {
            family: 0,
            name: "clear",
            info: unsafe {
                &*crate::fn_info!(map_proto_clear_thunk, 1; with_declared(0), with_flags(FLAGS))
            },
            length: 0,
        },
        NativeCollectionMethod {
            family: 0,
            name: "delete",
            info: unsafe {
                &*crate::fn_info!(map_proto_delete_thunk, 1; with_declared(1), with_flags(FLAGS))
            },
            length: 1,
        },
        NativeCollectionMethod {
            family: 0,
            name: "entries",
            info: unsafe {
                &*crate::fn_info!(map_proto_entries_thunk, 1; with_declared(0), with_flags(FLAGS))
            },
            length: 0,
        },
        NativeCollectionMethod {
            family: 0,
            name: "forEach",
            info: unsafe {
                &*crate::fn_info!(map_proto_foreach_thunk, 2; with_declared(1), with_flags(FLAGS))
            },
            length: 1,
        },
        NativeCollectionMethod {
            family: 0,
            name: "get",
            info: unsafe {
                &*crate::fn_info!(map_proto_get_thunk, 1; with_declared(1), with_flags(FLAGS))
            },
            length: 1,
        },
        NativeCollectionMethod {
            family: 0,
            name: "getOrInsert",
            info: unsafe {
                &*crate::fn_info!(map_proto_get_or_insert_thunk, 2; with_declared(2), with_flags(FLAGS))
            },
            length: 2,
        },
        NativeCollectionMethod {
            family: 0,
            name: "getOrInsertComputed",
            info: unsafe {
                &*crate::fn_info!(map_proto_get_or_insert_computed_thunk, 2; with_declared(2), with_flags(FLAGS))
            },
            length: 2,
        },
        NativeCollectionMethod {
            family: 0,
            name: "has",
            info: unsafe {
                &*crate::fn_info!(map_proto_has_thunk, 1; with_declared(1), with_flags(FLAGS))
            },
            length: 1,
        },
        NativeCollectionMethod {
            family: 0,
            name: "keys",
            info: unsafe {
                &*crate::fn_info!(map_proto_keys_thunk, 1; with_declared(0), with_flags(FLAGS))
            },
            length: 0,
        },
        NativeCollectionMethod {
            family: 0,
            name: "set",
            info: unsafe {
                &*crate::fn_info!(map_proto_set_thunk, 2; with_declared(2), with_flags(FLAGS))
            },
            length: 2,
        },
        NativeCollectionMethod {
            family: 0,
            name: "values",
            info: unsafe {
                &*crate::fn_info!(map_proto_values_thunk, 1; with_declared(0), with_flags(FLAGS))
            },
            length: 0,
        },
        NativeCollectionMethod {
            family: 1,
            name: "add",
            info: unsafe {
                &*crate::fn_info!(set_proto_add_thunk, 1; with_declared(1), with_flags(FLAGS))
            },
            length: 1,
        },
        NativeCollectionMethod {
            family: 1,
            name: "clear",
            info: unsafe {
                &*crate::fn_info!(set_proto_clear_thunk, 1; with_declared(0), with_flags(FLAGS))
            },
            length: 0,
        },
        NativeCollectionMethod {
            family: 1,
            name: "delete",
            info: unsafe {
                &*crate::fn_info!(set_proto_delete_thunk, 1; with_declared(1), with_flags(FLAGS))
            },
            length: 1,
        },
        NativeCollectionMethod {
            family: 1,
            name: "entries",
            info: unsafe {
                &*crate::fn_info!(set_proto_entries_thunk, 1; with_declared(0), with_flags(FLAGS))
            },
            length: 0,
        },
        NativeCollectionMethod {
            family: 1,
            name: "forEach",
            info: unsafe {
                &*crate::fn_info!(set_proto_foreach_thunk, 2; with_declared(1), with_flags(FLAGS))
            },
            length: 1,
        },
        NativeCollectionMethod {
            family: 1,
            name: "has",
            info: unsafe {
                &*crate::fn_info!(set_proto_has_thunk, 1; with_declared(1), with_flags(FLAGS))
            },
            length: 1,
        },
        NativeCollectionMethod {
            family: 1,
            name: "values",
            info: unsafe {
                &*crate::fn_info!(set_proto_values_thunk, 1; with_declared(0), with_flags(FLAGS))
            },
            length: 0,
        },
        NativeCollectionMethod {
            family: 2,
            name: "delete",
            info: unsafe {
                &*crate::fn_info!(weakmap_proto_delete_thunk, 1; with_declared(1), with_flags(FLAGS))
            },
            length: 1,
        },
        NativeCollectionMethod {
            family: 2,
            name: "get",
            info: unsafe {
                &*crate::fn_info!(weakmap_proto_get_thunk, 1; with_declared(1), with_flags(FLAGS))
            },
            length: 1,
        },
        NativeCollectionMethod {
            family: 2,
            name: "getOrInsert",
            info: unsafe {
                &*crate::fn_info!(weakmap_proto_get_or_insert_thunk, 2; with_declared(2), with_flags(FLAGS))
            },
            length: 2,
        },
        NativeCollectionMethod {
            family: 2,
            name: "getOrInsertComputed",
            info: unsafe {
                &*crate::fn_info!(weakmap_proto_get_or_insert_computed_thunk, 2; with_declared(2), with_flags(FLAGS))
            },
            length: 2,
        },
        NativeCollectionMethod {
            family: 2,
            name: "has",
            info: unsafe {
                &*crate::fn_info!(weakmap_proto_has_thunk, 1; with_declared(1), with_flags(FLAGS))
            },
            length: 1,
        },
        NativeCollectionMethod {
            family: 2,
            name: "set",
            info: unsafe {
                &*crate::fn_info!(weakmap_proto_set_thunk, 2; with_declared(2), with_flags(FLAGS))
            },
            length: 2,
        },
        NativeCollectionMethod {
            family: 3,
            name: "add",
            info: unsafe {
                &*crate::fn_info!(weakset_proto_add_thunk, 1; with_declared(1), with_flags(FLAGS))
            },
            length: 1,
        },
        NativeCollectionMethod {
            family: 3,
            name: "delete",
            info: unsafe {
                &*crate::fn_info!(weakset_proto_delete_thunk, 1; with_declared(1), with_flags(FLAGS))
            },
            length: 1,
        },
        NativeCollectionMethod {
            family: 3,
            name: "has",
            info: unsafe {
                &*crate::fn_info!(weakset_proto_has_thunk, 1; with_declared(1), with_flags(FLAGS))
            },
            length: 1,
        },
    ].into_iter().map(|method| (method, false)).chain(
        set_methods::methods().map(|(name, info, captures_proto)| {
            (NativeCollectionMethod { family: 1, name, info: unsafe { &*info }, length: 1 }, captures_proto)
        })
    )
}
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_collection_size_info(
    family: u32,
) -> Option<&'static crate::closure::JsFunctionInfo> {
    const FLAGS: u32 =
        crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT;
    Some(unsafe {
        &*match family {
            0 => {
                crate::fn_info!(map_proto_size_getter_thunk, 0; with_declared(0), with_flags(FLAGS))
            }
            1 => {
                crate::fn_info!(set_proto_size_getter_thunk, 0; with_declared(0), with_flags(FLAGS))
            }
            _ => return None,
        }
    })
}

#[cfg(test)]
mod subclass_tests;
