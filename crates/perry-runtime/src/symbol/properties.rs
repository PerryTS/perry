//! Symbol-keyed property side tables: data properties, descriptor attrs,
//! accessor definitions, deletion, has-own checks, computed function-name
//! inference, and the class-static symbol registry.

use super::*;
use crate::string::{StringHeader, js_string_from_bytes};

/// Look up the cached pointer for the registered `util.inspect.custom` symbol
/// (description `"nodejs.util.inspect.custom"`). Returns 0 if the symbol has
/// not been allocated yet — which means no user code has touched
/// `util.inspect.custom` so no object can possibly hold it as a key.
/// Used by the inspect formatter to detect the hook without iterating every
/// symbol entry. Refs #1201.
pub(crate) fn inspect_custom_symbol_ptr() -> usize {
    /// The registry's symbol once found: it is never freed, moved or replaced.
    static FOUND: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let found = FOUND.load(Ordering::Acquire);
    if found != 0 {
        return found;
    }
    let guard = SYMBOL_REGISTRY.lock().unwrap();
    if let Some(map) = guard.as_ref()
        && let Some(&ptr) = map.get("nodejs.util.inspect.custom")
    {
        FOUND.store(ptr, Ordering::Release);
        return ptr;
    }
    0
}

/// Is `obj` a plain record (no class; an object literal's anonymous one does
/// not count), on the default prototype or on none, that has no own
/// `[util.inspect.custom]` (`sym`)? Then [`js_object_get_symbol_property`]
/// answers `undefined` for it: it reads the own keys and a recorded prototype,
/// and this object has none. The runtime itself puts the symbol on
/// `URLSearchParams.prototype`, so its existence alone says nothing about a
/// program's objects (#18821). `false` proves nothing. Runs no code and
/// allocates nothing.
pub(crate) unsafe fn plain_object_lacks_inspect_custom(obj: f64, sym: f64) -> bool {
    // A host can answer a symbol read of any object.
    if cfg!(feature = "native-host-objects") {
        return false;
    }
    let bits = obj.to_bits();
    let Some(header) = crate::value::addr_class::pointer_value_header(bits) else {
        return false;
    };
    if !crate::gc_type_is_object!(header.obj_type)
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return false;
    }
    let object = (bits & POINTER_MASK) as *const crate::object::ObjectHeader;
    crate::object::shapes::object_is_plain_record(object)
        && matches!(
            crate::object::shapes::object_prototype_word(object),
            0 | crate::value::TAG_NULL
        )
        && !crate::object::is_class_object_ptr(object as *const u8)
        && own_symbol_slot(obj, sym).is_none()
}

pub(crate) fn clone_symbol_entries_for_obj_ptr(src_obj_ptr: usize) -> Vec<(usize, u64)> {
    if src_obj_ptr == 0 {
        return Vec::new();
    }
    if unsafe { crate::object::shaped_symbols::owner(src_obj_ptr).is_some() } {
        return unsafe { crate::object::shaped_symbols::entries(src_obj_ptr, false) }
            .into_iter()
            .filter(|(symbol, _)| unsafe {
                crate::object::shaped_symbols::accessor(src_obj_ptr, *symbol).is_none()
            })
            .collect();
    }
    Vec::new()
}

pub(crate) fn symbol_property_root_bits(owner: usize, sym_key: usize) -> Option<u64> {
    if unsafe { crate::object::shaped_symbols::owner(owner).is_some() } {
        return unsafe { crate::object::shaped_symbols::get(owner, sym_key) };
    }
    None
}

/// Install a symbol-keyed data descriptor after the caller has completed
/// `ValidateAndApplyPropertyDescriptor`. Unlike ordinary `[[Set]]`, this must
/// not be intercepted by the property's previous writable flag or setter.
pub(crate) unsafe fn define_symbol_data_property(obj_f64: f64, sym_f64: f64, value_f64: f64) {
    let obj_key = obj_key_from_f64(obj_f64);
    let sym_key = sym_key_from_f64(sym_f64);
    if obj_key == 0 || sym_key == 0 {
        return;
    }
    super::note_symbol_key_installed(sym_key);
    accessors::clear_symbol_accessor_property(obj_key, sym_key);
    store_object_symbol_property_root(obj_key, sym_key, value_f64.to_bits());
}

pub(crate) fn get_symbol_property_attrs(
    owner: usize,
    sym_key: usize,
) -> Option<crate::object::PropertyAttrs> {
    if unsafe { crate::object::shaped_symbols::owner(owner).is_some() } {
        return unsafe { crate::object::shaped_symbols::entry(owner, sym_key) }.map(|entry| {
            crate::object::PropertyAttrs {
                bits: crate::object::key_attrs::entry_to_attr_bits(entry),
            }
        });
    }
    None
}

pub(crate) fn set_symbol_property_attrs(
    owner: usize,
    sym_key: usize,
    attrs: crate::object::PropertyAttrs,
) {
    if owner == 0 || sym_key == 0 {
        return;
    }
    let _holder_edit = crate::object::descriptor_state::HolderEdit::new(owner);
    if unsafe { crate::object::shaped_symbols::owner(owner).is_some() } {
        let old = unsafe { crate::object::shaped_symbols::entry(owner, sym_key) }.unwrap_or(0);
        unsafe {
            crate::object::shaped_symbols::set_entry(
                owner,
                sym_key,
                (old & !crate::object::key_attrs::ENTRY_ATTR_MASK)
                    | crate::object::key_attrs::attr_bits_to_entry(attrs.bits),
            );
        }
        return;
    }
    debug_assert!(
        false,
        "symbol descriptor owner must have an ordinary holder"
    );
}

pub(crate) unsafe fn js_object_delete_symbol_property(obj_f64: f64, sym_f64: f64) -> i32 {
    let obj_key = obj_key_from_f64(obj_f64);
    let sym_key = sym_key_from_f64(sym_f64);
    if obj_key == 0 || sym_key == 0 {
        return 1;
    }
    if get_symbol_property_attrs(obj_key, sym_key).is_some_and(|attrs| !attrs.configurable()) {
        return 0;
    }
    // `delete Array.prototype[Symbol.iterator]` — the builtin iterator is
    // virtual (native dispatch, not in the side table), so the delete must
    // still flip the modified flag for `js_get_iterator` to throw per spec.
    crate::object::map_set_subclass::note_iterator_symbol_write(obj_key, sym_key);

    if crate::object::shaped_symbols::delete(obj_key, sym_key) {
        return 1;
    }
    1
}

/// #6710: clear every per-handle JS-property side table for a recycled handle
/// id (the string expando table AND the symbol tables). Called on the MAIN
/// (JS-owning) thread from perry-ext-http just before a recycled
/// `IncomingMessage`/`ServerResponse` id is handed to a new request's handler,
/// so no request inherits a prior request's `req.__rid` / `isRSCRequest` /
/// `NextInternalRequestMeta`. The `handle` id equals `obj_key_from_f64` of the
/// handle's NaN-boxed pointer, so one id keys all four tables.
#[unsafe(no_mangle)]
pub extern "C" fn js_handle_clear_side_tables(handle: i64) {
    if handle == 0 {
        return;
    }
    crate::object::handle_expando::handle_expando_clear(handle);
}

pub(crate) fn symbol_property_is_enumerable(owner: usize, sym_key: usize) -> bool {
    get_symbol_property_attrs(owner, sym_key)
        .map(|attrs| attrs.enumerable())
        .unwrap_or(true)
}

pub(crate) fn symbol_accessor_descriptor_bits(owner: usize, sym_key: usize) -> Option<(u64, u64)> {
    accessors::symbol_accessor_property_by_key(owner, sym_key).map(|acc| (acc.get, acc.set))
}

pub(crate) unsafe fn reflect_symbol_getter_closure_bits(obj_f64: f64, sym_f64: f64) -> Option<u64> {
    let obj_key = obj_key_from_f64(obj_f64);
    let sym_key = sym_key_from_f64(sym_f64);
    if obj_key == 0 || sym_key == 0 {
        return None;
    }
    let acc = accessors::symbol_accessor_property_by_key(obj_key, sym_key)?;
    if acc.get != 0 { Some(acc.get) } else { Some(0) }
}

pub(crate) unsafe fn js_object_has_own_symbol_property(obj_f64: f64, sym_f64: f64) -> bool {
    let bits = obj_f64.to_bits();
    if let Some(class_id) = crate::object::class_value::class_ref_word(bits) {
        return class_static_symbol_lookup(class_id, sym_f64).is_some();
    }
    let obj_key = obj_key_from_f64(obj_f64);
    let sym_key = sym_key_from_f64(sym_f64);
    if obj_key == 0 || sym_key == 0 {
        return false;
    }
    match crate::object::shaped_symbols::owner(obj_key) {
        Some(crate::object::descriptor_state::KeyTarget::Object(object)) => {
            return crate::object::shaped_symbols::position(object, sym_key).is_some();
        }
        Some(crate::object::descriptor_state::KeyTarget::Function(p)) => {
            return crate::closure::props::fn_sym_has(p, sym_key);
        }
        None => {}
    }
    accessors::has_own_symbol_accessor(obj_key, sym_key)
        || object_symbol_data_property_exists(obj_key, sym_key)
}

/// Define (or merge) a symbol-keyed accessor on an object literal, delegating
/// to the shared symbol-accessor side table. Separate `get`/`set` definitions
/// for the same key accumulate, matching `Object.defineProperty` semantics.
pub(crate) unsafe fn js_object_define_symbol_accessor(
    obj_f64: f64,
    sym_f64: f64,
    getter: f64,
    setter: f64,
) -> f64 {
    let obj_key = obj_key_from_f64(obj_f64);
    let sym_key = sym_key_from_f64(sym_f64);
    if obj_key == 0 || sym_key == 0 {
        return obj_f64;
    }
    let existing = accessors::symbol_accessor_property(obj_f64, sym_f64);
    let undef = crate::value::TAG_UNDEFINED;
    let get_bits = if getter.to_bits() == undef {
        existing.map(|a| a.get).unwrap_or(0)
    } else {
        crate::closure::clone_closure_rebind_this(getter.to_bits(), obj_f64)
    };
    let set_bits = if setter.to_bits() == undef {
        existing.map(|a| a.set).unwrap_or(0)
    } else {
        crate::closure::clone_closure_rebind_this(setter.to_bits(), obj_f64)
    };
    accessors::set_symbol_accessor_property(obj_f64, sym_f64, get_bits, set_bits);
    obj_f64
}

/// Set a closure value's `.name` (if not already named) given its NaN-boxed
/// bits. Returns silently for non-closure values. Shared by the symbol-key and
/// string-key computed-name inference paths.
unsafe fn register_closure_name_if_absent(val_bits: u64, name: &str) {
    let val_tag = val_bits & 0xFFFF_0000_0000_0000;
    if val_tag != POINTER_TAG {
        return;
    }
    let val_addr = (val_bits & POINTER_MASK) as usize;
    // #6320: the old `<= 0x10000` floor sits an order of magnitude below
    // `HANDLE_BAND_MAX`, so a registry id NaN-boxed under POINTER_TAG passed it
    // and the `*(addr - 8)` GcHeader read faulted on unmapped low memory:
    // `{ [Symbol.toPrimitive]: new Proxy(fn, {}) }` routes the proxy VALUE
    // through here for `fn.name` inference (proxy id 0xF000D → read at 0xF0005).
    // `try_read_gc_header` owns the band + heap-range + slab checks.
    let Some(gc_header) = crate::value::addr_class::try_read_gc_header(val_addr) else {
        return;
    };
    if gc_header.obj_type != crate::gc::GC_TYPE_CLOSURE {
        return;
    }
    let val_ptr = val_addr as *const u8;
    let closure_ptr = val_ptr as *const crate::closure::ClosureHeader;
    // A header whose info word is not yet written (null) names nothing.
    if (*closure_ptr).info.is_null() {
        return;
    }
    let func_ptr = (*closure_ptr).code();
    if func_ptr.is_null() {
        return;
    }
    crate::builtins::register_function_name_if_absent(&*(*closure_ptr).info, name);
}

unsafe fn infer_symbol_function_name(sym_key: usize, val_bits: u64) {
    let sym_ptr = sym_key as *const SymbolHeader;
    // Spec: a symbol key with an *undefined* description names the function the
    // empty string `""`; a symbol with a (possibly empty) string description
    // names it `"[" + description + "]"`. Distinguish "no description" (→ `""`)
    // from `Symbol("")` (→ `"[]"`).
    let desc =
        symbol_description_text(sym_ptr).map(|s| String::from_utf8_lossy(s.as_ref()).into_owned());
    let inferred = match desc {
        Some(d) => format!("[{}]", d),
        None => String::new(),
    };
    register_closure_name_if_absent(val_bits, &inferred);
}

/// Resolve (and cache) the registered `Symbol.for("NextInternalRequestMeta")`
/// pointer used by Next.js to stash per-request metadata on the underlying
/// IncomingMessage handle. Returns the symbol's stable `sym_key` (its leaked
/// `SymbolHeader*`), or 0 if it can't be resolved. The undefined-write wipe
/// guard below is narrowed to THIS symbol so ordinary handle symbol writes —
/// including clearing a non-metadata symbol with `undefined` — behave normally.
fn next_request_meta_sym_key() -> usize {
    use std::sync::atomic::{AtomicUsize, Ordering};
    // 0 = "not resolved yet", usize::MAX would be a sentinel we never need
    // because the registered symbol pointer is always a real, non-zero address.
    static CACHED: AtomicUsize = AtomicUsize::new(0);
    let cached = CACHED.load(Ordering::Relaxed);
    if cached != 0 {
        return cached;
    }
    const KEY: &[u8] = b"NextInternalRequestMeta";
    let sym_key = unsafe {
        let kh = js_string_from_bytes(KEY.as_ptr(), KEY.len() as u32);
        let key_f64 = crate::value::js_nanbox_string(kh as i64);
        let sym = super::constructors::js_symbol_for(key_f64);
        sym_key_from_f64(sym)
    };
    if sym_key != 0 {
        CACHED.store(sym_key, Ordering::Relaxed);
    }
    sym_key
}

/// Who writes: the runtime installing a member, which ignores what the
/// receiver inherits, or a program's `[[Set]]`.
#[derive(Clone, Copy, PartialEq)]
enum Store {
    Install,
    Set { strict: bool },
}

/// A refused store: a TypeError in strict code, nothing elsewhere.
unsafe fn refuse(store: Store, obj_f64: f64, sym_f64: f64, value_f64: f64) -> f64 {
    if store == (Store::Set { strict: true }) {
        crate::error::throw_refused_write(obj_f64, sym_f64);
    }
    value_f64
}

/// `proto` is a builtin prototype that the program has not written, and `sym`
/// is none of the well-known symbols, the only ones its chain carries.
unsafe fn holds_only_well_known_symbols(proto: f64, sym: f64) -> bool {
    use crate::object::builtin_proto::{BuiltinProto, pristine};
    let symbol = sym_key_from_f64(sym) as *const SymbolHeader;
    let proto = crate::value::js_nanbox_get_pointer(proto) as *const crate::ObjectHeader;
    (*symbol).registered & perry_abi::SYMBOL_WELL_KNOWN == 0
        && (proto as usize == crate::array::array_prototype_addr_if_resolved()
            && pristine(BuiltinProto::Array)
            || BuiltinProto::REALM.iter().any(|&(family, _)| {
                std::ptr::eq(crate::agent_ptrs::intrinsic_proto(family as usize), proto)
                    && pristine(family)
            }))
}

unsafe fn set_symbol_property(obj_f64: f64, sym_f64: f64, value_f64: f64, store: Store) -> f64 {
    // DEC 243(3): on an ordinary receiver a symbol store is the probe store,
    // as a string key's is: an own plain entry in place, an absent key by the
    // canonical key-add transition. Everything else takes the [[Set]] below.
    if super::js_is_symbol(sym_f64) != 0
        && crate::object::layout_probe::symbol_store(
            obj_f64.to_bits(),
            sym_f64.to_bits(),
            value_f64,
        )
    {
        return value_f64;
    }
    if let Some(acc) = accessors::symbol_accessor_property(obj_f64, sym_f64) {
        if acc.set == 0 {
            return refuse(store, obj_f64, sym_f64, value_f64);
        }
        // #10481: the setter runs with the object written to as `this`.
        return accessors::invoke_symbol_accessor_setter(acc.set, obj_f64, value_f64);
    }
    let obj_key = obj_key_from_f64(obj_f64);
    let sym_key = sym_key_from_f64(sym_f64);
    if obj_key == 0 || sym_key == 0 {
        return value_f64;
    }
    super::note_symbol_key_installed(sym_key);
    // #5437 (Next.js): a native HANDLE (small-id NaN-boxed POINTER, e.g. the
    // node:http IncomingMessage) carries per-request metadata in the symbol
    // side table keyed by its handle id. Node shares one metadata object by
    // reference across every wrapper that re-`new`s around the same
    // IncomingMessage, so a wrapper write-back like
    // `this._req[NEXT_REQUEST_META] = this[NEXT_REQUEST_META]` is harmless when
    // `this[...]` is the shared object. In Perry a late-bundled wrapper can
    // reach that write-back with an *undefined* `this[...]`, which would CLOBBER
    // the handle's existing (non-undefined) metadata — wiping
    // `resolvedPathname` and tripping Next's `resolvedPathname must be set`
    // invariant. Treat an `undefined` write onto a handle-band receiver that
    // already holds a non-undefined entry as a no-op: it never *adds*
    // information, and the by-reference object the handle still points at is
    // exactly what Node would keep.
    //
    // Gated narrowly so it only protects the Next request-metadata flow:
    //   (1) the symbol is `Symbol.for("NextInternalRequestMeta")`,
    //   (2) the receiver is a handle-band value (id below HANDLE_BAND_MAX and
    //       not a real heap object),
    //   (3) the write value is `undefined`, and
    //   (4) a non-undefined entry already exists.
    // Any OTHER symbol on a handle — including legitimately clearing it by
    // writing `undefined` — falls through to the normal store path below.
    {
        let meta_key = next_request_meta_sym_key();
        if meta_key != 0
            && sym_key == meta_key
            && crate::value::JSValue::from_bits(obj_f64.to_bits()).is_handle()
            && value_f64.to_bits() == TAG_UNDEFINED
            && let Some(existing) = symbol_property_root_bits(obj_key, sym_key)
            && existing != TAG_UNDEFINED
        {
            return value_f64;
        }
    }
    // `Array.prototype[Symbol.iterator] = fn` disables the array fast path in
    // `js_get_iterator` so destructuring / GetIterator see the patched method.
    crate::object::map_set_subclass::note_iterator_symbol_write(obj_key, sym_key);
    let has_own_data = object_symbol_data_property_exists(obj_key, sym_key);
    // #10481: an INHERITED symbol accessor's setter runs even on a
    // non-extensible receiver — [[Set]] through an inherited accessor never
    // creates a new own property, so OBJ_FLAG_NO_EXTEND (checked below) must
    // not block it. Resolve the actual prototype descriptor before the
    // extensibility gate; declaration metadata cannot supply a setter.
    let mut operands = (obj_f64, sym_f64, value_f64);
    if !has_own_data {
        let bits = obj_f64.to_bits();
        if store != Store::Install
            && crate::value::addr_class::is_above_handle_band(obj_key)
            && crate::value::JSValue::from_bits(bits).is_pointer()
        {
            // OrdinarySet step 2: the nearest holder on the chain decides. The
            // walk can build a prototype or run a setter, so it can collect.
            use crate::object::property_ops;
            let scope = crate::gc::RuntimeHandleScope::new();
            let rooted = [obj_f64, sym_f64, value_f64].map(|v| scope.root_nanbox_f64(v));
            let live = || rooted.each_ref().map(|h| h.get_nanbox_f64());
            let proto = crate::object::js_object_get_prototype_of(obj_f64);
            let [obj, sym, value] = live();
            let decided = if crate::value::JSValue::from_bits(proto.to_bits()).is_pointer()
                && !holds_only_well_known_symbols(proto, sym)
            {
                property_ops::set_interceptor(proto, sym, value, obj)
            } else {
                None
            };
            let [obj, sym, value] = live();
            match decided {
                Some(true) => return value,
                Some(false) => return refuse(store, obj, sym, value),
                None => operands = (obj, sym, value),
            }
        } else {
            let lookup = crate::object::class_value::class_ref_word(bits)
                .map(crate::object::class_value::class_value)
                .unwrap_or(obj_f64);
            let jsval = crate::value::JSValue::from_bits(lookup.to_bits());
            if jsval.is_pointer() {
                let ptr = jsval.as_pointer::<crate::object::ObjectHeader>();
                // `is_valid_obj_ptr` is only a floor check and deliberately does
                // NOT reject the fetch/zlib/proxy handle bands (see its own doc).
                // Handles are pointer-tagged with small addresses, so a handle
                // receiver would reach the deref below and segfault on Linux while
                // macOS hides it (#1843/#4004/#4665/#4800/#6271). `is_above_handle_band`
                // is the sanctioned predicate for "may be treated as a heap address".
                if !ptr.is_null()
                    && crate::value::addr_class::is_above_handle_band(ptr as usize)
                    && accessors::symbol_may_have_accessor(sym_key)
                    && let Some((_, set_bits)) =
                        super::get::inherited_symbol_accessor(lookup, sym_f64)
                {
                    return accessors::invoke_symbol_accessor_setter(set_bits, obj_f64, value_f64);
                }
            }
        }
    }
    let (obj_f64, sym_f64, value_f64) = operands;
    let (obj_key, sym_key) = (obj_key_from_f64(obj_f64), sym_key_from_f64(sym_f64));
    // Frozen / sealed / non-extensible receivers reject symbol-keyed writes
    // like string-keyed ones: an existing prop is non-writable when frozen
    // (or its per-symbol attrs say so), a new prop is forbidden when
    // non-extensible. Only heap receivers carry the GC flag word.
    //
    // `try_read_gc_header` rejects the whole handle band (and misaligned or
    // slab addresses) before dereferencing. A hand-typed `>= 0x10000` floor
    // plus `is_valid_obj_ptr` is not enough: Web Fetch handles
    // (Request/Response/Headers) live above that floor, and
    // `Reflect.set(new Request(url), sym, v)` read an unmapped GcHeader.
    if (obj_f64.to_bits() >> 48) == 0x7FFD
        && let Some(gc) = crate::value::addr_class::try_read_gc_header(obj_key)
    {
        let flags = gc._reserved;
        let refused = if has_own_data {
            flags & crate::gc::OBJ_FLAG_FROZEN != 0
                || get_symbol_property_attrs(obj_key, sym_key)
                    .is_some_and(|attrs| !attrs.writable())
        } else {
            flags & crate::gc::OBJ_FLAG_NO_EXTEND != 0
        };
        if refused {
            return refuse(store, obj_f64, sym_f64, value_f64);
        }
    }
    accessors::clear_symbol_accessor_property(obj_key, sym_key);
    store_object_symbol_property_root(obj_key, sym_key, value_f64.to_bits());
    value_f64
}

fn object_symbol_data_property_exists(obj_key: usize, sym_key: usize) -> bool {
    if unsafe { crate::object::shaped_symbols::owner(obj_key).is_some() } {
        return unsafe { crate::object::shaped_symbols::entry(obj_key, sym_key) }
            .is_some_and(|entry| entry & crate::object::key_attrs::ENTRY_ACCESSOR == 0);
    }
    false
}

/// True when an existing symbol-keyed own data property is non-writable — the
/// receiver was frozen (`Object.freeze`), or the per-symbol attrs recorded via
/// `Object.defineProperty(obj, sym, {writable:false})` say so. Mirrors the
/// frozen / non-writable rejection in `set_symbol_property`, but as a query so
/// the ordinary-`[[Set]]` walk (`own_set_descriptor`) can report the slot as
/// read-only and let a strict write throw. `obj_f64` / `sym_f64` are the same
/// NaN-boxed values passed to the symbol setters.
pub(crate) fn symbol_property_is_non_writable(obj_f64: f64, sym_f64: f64) -> bool {
    let obj_key = unsafe { obj_key_from_f64(obj_f64) };
    let sym_key = unsafe { sym_key_from_f64(sym_f64) };
    if obj_key == 0 || sym_key == 0 {
        return false;
    }
    // Only heap receivers carry the GC integrity flag word; see
    // `set_symbol_property` for why this must reject the whole handle band.
    if (obj_f64.to_bits() >> 48) == 0x7FFD
        && let Some(gc) = unsafe { crate::value::addr_class::try_read_gc_header(obj_key) }
    {
        let flags = gc._reserved;
        if flags & crate::gc::OBJ_FLAG_FROZEN != 0 {
            return true;
        }
    }
    get_symbol_property_attrs(obj_key, sym_key).is_some_and(|attrs| !attrs.writable())
}

/// Installs `value` as the Symbol-keyed member `sym` of `obj`, whatever `obj`
/// inherits under that key. A program's assignment is
/// [`set_symbol_property_with_strictness`]. Returns the value (NaN-boxed).
///
/// # Safety
/// `obj_f64`, `sym_f64` and `value_f64` must be live JavaScript values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_object_set_symbol_property(
    obj_f64: f64,
    sym_f64: f64,
    value_f64: f64,
) -> f64 {
    store_symbol_property(obj_f64, sym_f64, value_f64, Store::Install)
}

/// `obj[sym] = value` of a program: a store that `obj` or its prototype chain
/// refuses throws in strict code.
pub(crate) unsafe fn set_symbol_property_with_strictness(
    obj_f64: f64,
    sym_f64: f64,
    value_f64: f64,
    strict: i32,
) -> f64 {
    let strict = strict != 0;
    store_symbol_property(obj_f64, sym_f64, value_f64, Store::Set { strict })
}

#[inline(always)]
unsafe fn store_symbol_property(obj_f64: f64, sym_f64: f64, value_f64: f64, store: Store) -> f64 {
    // #6160: a runtime symbol assignment onto a class constructor
    // (`(C as any)[sym] = v`) targets an INT32-tagged class ref, which has no
    // heap address — `set_symbol_property` keys the own-symbol side table by
    // `obj_key_from_f64`, which returns 0 for a non-pointer receiver, so the
    // write was silently dropped and `sym in C` / `C[sym]` came back undefined.
    // Store it as a static Symbol-keyed member of the class function object, the same
    // table `static [sym] = v` uses and that the class-ref arms of
    // `js_object_get_symbol_property` / `js_object_has_property` already read.
    if let Some(class_id) = crate::object::class_ref_id(obj_f64) {
        let sym_key = sym_key_from_f64(sym_f64);
        if sym_key != 0 {
            return class_ref_symbol_write(class_id, obj_f64, sym_f64, sym_key, value_f64, store);
        }
    }
    if crate::process::is_process_env_ptr(obj_f64.to_bits() as usize) {
        crate::process::refuse_env_symbol();
    }
    if let Some(owner) = crate::typedarray_props::typed_array_addr_from_value(obj_f64) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let value = scope.root_nanbox_f64(value_f64);
        let sym = scope.root_nanbox_f64(sym_f64);
        if !crate::typedarray_props::set_symbol(owner, sym_f64, value_f64) {
            refuse(store, obj_f64, sym.get_nanbox_f64(), value.get_nanbox_f64());
        }
        return value.get_nanbox_f64();
    }
    set_symbol_property(obj_f64, sym_f64, value_f64, store)
}

/// A symbol-keyed write onto a class constructor (the class arm of
/// [`store_symbol_property`]). A declared `static get/set [sym]`
/// is an own accessor property of its class function object, and an
/// accessor's key carries the symbol's accessor bit. With the bit set and no
/// own data member, the write is [[Set]]: the walk runs an own or inherited
/// setter with `this` = the class written to, and a getter-only accessor
/// stores nothing (strict: TypeError). Otherwise the class's own data member
/// is stored or updated; the walk updates one through this entry, so it never
/// re-enters the walk. Out of line: the exported entry stays the small body
/// its runtime callers inline.
#[inline(never)]
unsafe fn class_ref_symbol_write(
    class_id: u32,
    obj_f64: f64,
    sym_f64: f64,
    sym_key: usize,
    value_f64: f64,
    store: Store,
) -> f64 {
    let strict = i32::from(store == Store::Set { strict: true });
    if (obj_f64.to_bits() >> 48) == 0x7FFD
        && (store != Store::Install || accessors::symbol_may_have_accessor(sym_key))
        && !object_symbol_data_property_exists(obj_key_from_f64(obj_f64), sym_key)
    {
        return crate::proxy::js_put_value_set(obj_f64, sym_f64, value_f64, obj_f64, strict);
    }
    let refused = if class_static_symbol_lookup(class_id, sym_f64).is_some() {
        symbol_property_is_non_writable(crate::object::class_value::class_value(class_id), sym_f64)
    } else {
        crate::value::js_is_truthy(crate::object::js_object_is_extensible(obj_f64)) == 0
    };
    if refused {
        return refuse(store, obj_f64, sym_f64, value_f64);
    }
    super::store_class_static_symbol_root(class_id, sym_key, value_f64.to_bits());
    value_f64
}

/// Computed-key object literal function-name inference. Storage stays on the
/// normal IndexSet path, but object literals get Node's `[symbol.description]`
/// name for anonymous functions assigned under symbol keys.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_object_literal_infer_computed_function_name(
    key_f64: f64,
    value_f64: f64,
) -> f64 {
    let sym_key = sym_key_from_f64(key_f64);
    if sym_key != 0 {
        infer_symbol_function_name(sym_key, value_f64.to_bits());
        return value_f64;
    }
    // A computed *string* (or stringified numeric) key names the function after
    // the key itself: `{ ["sk"]: function(){} }.sk.name === "sk"`,
    // `{ [1]: () => {} }[1].name === "1"`. The key arriving here has already
    // passed through ToPropertyKey, so a non-symbol key is a string value.
    let key_ptr = crate::value::js_get_string_pointer_unified(key_f64) as *const StringHeader;
    if let Some(name) = str_from_header(key_ptr) {
        register_closure_name_if_absent(value_f64.to_bits(), &name);
    }
    value_f64
}

unsafe fn js_object_set_symbol_property_infer_name(
    obj_f64: f64,
    sym_f64: f64,
    value_f64: f64,
) -> f64 {
    let stored = set_symbol_property(obj_f64, sym_f64, value_f64, Store::Install);
    js_object_literal_infer_computed_function_name(sym_f64, value_f64);
    stored
}

/// Register a static Symbol-keyed field on a class. Called once per
/// class + static computed-key field at module init.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_class_register_static_symbol(
    class_id: u32,
    sym: f64,
    value: f64,
) {
    let sym_key = sym_key_from_f64(sym);
    if class_id == 0 {
        return;
    }
    if sym_key == 0 {
        // Computed STATIC field whose key evaluated to a non-symbol —
        // ToPropertyKey makes it a string. A "prototype"-named static field
        // is a TypeError per ClassDefinitionEvaluation; anything else
        // becomes an ordinary own static data property (numeric keys, a
        // computed "constructor", drizzle-style `static [name] = v`).
        // #6943: `js_string_coerce` allocates for every non-heap-string key and
        // runs a user `toString` / `valueOf` for an object key, so it can
        // trigger a GC that **evacuates**. `value` is the static field's stored
        // payload — it goes straight into `class_dynamic_prop_root_store`
        // below, so a stale one plants a dangling pointer in a live side table.
        let scope = crate::gc::RuntimeHandleScope::new();
        let value_handle = scope.root_nanbox_f64(value);
        let key_str = crate::builtins::js_string_coerce(sym);
        let value = value_handle.get_nanbox_f64();
        if key_str.is_null() {
            return;
        }
        let name_ptr = (key_str as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        let name_len = (*key_str).byte_len as usize;
        let Ok(name) = std::str::from_utf8(std::slice::from_raw_parts(name_ptr, name_len)) else {
            return;
        };
        if name == "prototype" {
            let msg = "Classes may not have a static property named 'prototype'";
            let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
            crate::exception::throw_core(crate::error::CoreError::type_error(s));
        }
        crate::object::class_static_field_define(class_id, name, value);
        return;
    }
    store_class_static_symbol_root(class_id, sym_key, value.to_bits());
}

/// Look up a static Symbol-keyed property on a class by class_id.
/// Returns the stored value bits or `None` if no entry. Refs #420.
#[inline]
pub fn class_static_symbol_lookup(class_id: u32, sym_f64: f64) -> Option<u64> {
    if super::CLASS_STATIC_SYMBOLS_LATCH.is_idle() {
        return None;
    }
    class_static_symbol_lookup_slow(class_id, sym_f64)
}

#[inline(never)]
fn class_static_symbol_lookup_slow(class_id: u32, sym_f64: f64) -> Option<u64> {
    let sym_key = unsafe { sym_key_from_f64(sym_f64) };
    if class_id == 0 || sym_key == 0 {
        return None;
    }
    let owner = crate::object::class_value::class_value_if_minted(class_id)? as usize;
    symbol_property_root_bits(owner, sym_key)
}

/// [`class_static_symbol_lookup`] up the class's constructor chain: a
/// subclass constructor inherits its parent's static symbol properties
/// (its [[Prototype]] is the parent constructor).
pub fn class_static_symbol_lookup_in_chain(class_id: u32, sym_f64: f64) -> Option<u64> {
    if super::CLASS_STATIC_SYMBOLS_LATCH.is_idle() {
        return None;
    }
    let mut cid = class_id;
    let mut depth = 0;
    while cid != 0 && depth < 64 {
        if let Some(bits) = class_static_symbol_lookup_slow(cid, sym_f64) {
            return Some(bits);
        }
        cid = match crate::object::get_parent_class_id(cid) {
            Some(p) if p != cid => p,
            _ => return None,
        };
        depth += 1;
    }
    None
}

/// A class's own static symbol keys, including accessors, in creation order.
pub(crate) fn class_static_symbol_keys_for_class(class_id: u32) -> Vec<usize> {
    if class_id == 0 {
        return Vec::new();
    }
    let Some(owner) = crate::object::class_value::class_value_if_minted(class_id) else {
        return Vec::new();
    };
    unsafe { crate::object::shaped_symbols::entries(owner as usize, false) }
        .into_iter()
        .map(|(sym_key, _)| sym_key)
        .collect()
}

/// `Object.prototype.hasOwnProperty.call(obj, sym)` for Symbol keys.
/// Refs #420 — drizzle's `is(value, type)` checks entityKind which is a Symbol.
///
/// When `obj` is an INT32-tagged class ref, also consult
/// the class function object's static symbol properties.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_object_has_own_symbol(obj_f64: f64, sym_f64: f64) -> bool {
    let bits = obj_f64.to_bits();
    if let Some(class_id) = crate::object::class_value::class_ref_word(bits) {
        return class_static_symbol_lookup(class_id, sym_f64).is_some();
    }
    let obj_key = obj_key_from_f64(obj_f64);
    let sym_key = sym_key_from_f64(sym_f64);
    if obj_key == 0 || sym_key == 0 {
        return false;
    }
    if accessors::has_own_symbol_accessor(obj_key, sym_key) {
        return true;
    }
    if crate::object::shaped_symbols::owner(obj_key).is_some() {
        return crate::object::shaped_symbols::entry(obj_key, sym_key).is_some();
    }
    false
}

/// Set a method on an object keyed by a symbol. Mirrors
/// `js_object_set_symbol_property` but ALSO binds the closure's reserved
/// `this` slot to `obj_f64` so `[Symbol.toPrimitive](hint) { return this.value }`
/// reads the container when called from `js_to_primitive` at runtime.
///
/// Layout assumption: the last capture slot is the reserved `this` slot
/// (matches `lower_object_literal`'s patching for static-key methods).
/// Only used by HIR for computed-key method props with `captures_this=true`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_object_set_symbol_method(
    obj_f64: f64,
    sym_f64: f64,
    closure_f64: f64,
) -> f64 {
    // #7154 review: `bind_reserved_this_slot` is a *collection point* (see the
    // note on that function). Every value that outlives it — the receiver, the
    // symbol, the closure — is rooted and re-derived afterwards rather than
    // carried in a raw register across it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_nanbox_f64(obj_f64);
    let sym_h = scope.root_nanbox_f64(sym_f64);
    let closure_h = scope.root_nanbox_f64(closure_f64);
    bind_reserved_this_slot(closure_h.get_nanbox_f64(), obj_h.get_nanbox_f64());
    js_object_set_symbol_property_infer_name(
        obj_h.get_nanbox_f64(),
        sym_h.get_nanbox_f64(),
        closure_h.get_nanbox_f64(),
    )
}

/// Patch the closure's reserved (LAST) capture slot with `obj_f64` so a
/// `this`-reading object-literal method reads its container. No-op for any
/// value that is not a real heap `ClosureHeader` — shared by
/// [`js_object_set_symbol_method`] and [`js_object_set_method_by_name`].
///
/// #6320: both call sites hand-rolled the CLOSURE_MAGIC probe behind an
/// `0x1000` floor — an order of magnitude below `HANDLE_BAND_MAX`, so a
/// registry handle (revocable-proxy id, fetch/zlib stream, stdlib id) NaN-boxed
/// under POINTER_TAG passed the floor and the `*(addr + 12)` read faulted on
/// unmapped low memory. `closure::is_closure_ptr` owns the check: it rejects the
/// handle band, non-heap addresses and misalignment before any dereference. A
/// non-closure value (e.g. a Proxy of a function) has no capture array to patch,
/// so it is simply stored as-is; the call site then dispatches it through the
/// proxy `[[Call]]` path.
///
/// #7154: the store MUST go through `js_closure_set_capture_f64`, not a raw
/// `*slot = bits`. A closure is allocated `GC_LAYOUT_POINTER_FREE` and only
/// leaves that state when a capture store *records* the pointer
/// (`layout_note_slot`). `heap_payload_slot_selection` short-circuits on
/// `POINTER_FREE` and skips the ENTIRE capture payload without consulting any
/// mask, so a raw store left the receiver untraced: the evacuating young-gen
/// minor neither kept it alive nor rewrote the slot when it moved, and the
/// method later read a pointer into reclaimed nursery memory ("value is not a
/// function", or a SIGSEGV in the collector on the next cycle). The raw store
/// also skipped the write barrier, so an old-gen closure -> young receiver edge
/// never entered the remembered set.
///
/// ***TREAT THIS FUNCTION AS A COLLECTION POINT.*** The barriered store reaches
/// `layout_note_slot` (which resolves forwarded headers recursively and can
/// populate the layout side tables) and `runtime_write_barrier_gc_slot` (which
/// can insert into the remembered set). Neither allocates from the arena
/// *today*, so no caller is miscompiled right now — but that is a reachability
/// argument about someone else's code, and #7114 is what happens when one of
/// those goes stale. Callers root `obj_f64`/`closure_f64` across this call and
/// re-derive afterwards instead of relying on it; both entry points do.
/// `c_ptr` is derived from `closure_f64` immediately before its only use, with
/// no intervening call.
unsafe fn bind_reserved_this_slot(closure_f64: f64, obj_f64: f64) {
    let c_bits = closure_f64.to_bits();
    if c_bits & 0xFFFF_0000_0000_0000 != POINTER_TAG {
        return;
    }
    let c_addr = (c_bits & POINTER_MASK) as usize;
    if !crate::closure::is_closure_ptr(c_addr) {
        return;
    }
    let c_ptr = c_addr as *mut crate::closure::ClosureHeader;
    let real_count = crate::closure::real_capture_count((*c_ptr).capture_count);
    if real_count >= 1 {
        crate::closure::js_closure_set_capture_f64(c_ptr, real_count - 1, obj_f64);
    }
}

/// #809: string-key analog of [`js_object_set_symbol_method`]. Sets
/// `obj[key] = closure` by NAME (not the symbol side-table) and ALSO binds
/// the closure's reserved `this` slot to `obj_f64` so a method written
/// AFTER a `...spread` in an object literal still reads the right receiver.
///
/// Used by the ordered-IIFE lowering of object literals that interleave a
/// spread with `this`-binding methods (Effect `HashRing.ts` `Proto`). The
/// non-spread fast path patches `this` post-build in codegen; this helper
/// is the runtime equivalent for the ordered path where the closure flows
/// in as a call argument.
///
/// Layout assumption (identical to `js_object_set_symbol_method`): the
/// LAST capture slot is the reserved `this` slot.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_object_set_method_by_name(
    obj_f64: f64,
    key_f64: f64,
    closure_f64: f64,
) -> f64 {
    // #7154 review: `bind_reserved_this_slot` is a collection point (see its
    // doc comment), and step 2 dereferences the receiver as an `ObjectHeader`.
    // Root the receiver, key and closure across step 1 and re-derive every raw
    // pointer from the handles afterwards, so a minor GC inside the barriered
    // capture store cannot leave `obj_ptr` naming a from-space copy — the #7114
    // failure shape (an operand register outliving a collection point).
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_nanbox_f64(obj_f64);
    let key_h = scope.root_nanbox_f64(key_f64);
    let closure_h = scope.root_nanbox_f64(closure_f64);

    // 1) Patch the closure's reserved (last) `this` capture slot with obj.
    //    No-op for anything that is not a real heap closure (#6320).
    bind_reserved_this_slot(closure_h.get_nanbox_f64(), obj_h.get_nanbox_f64());

    // 2) Set the field by name. `js_object_set_field_by_name` strips the
    //    NaN-box tag off `obj` itself, so passing the raw bits is fine; the
    //    key must be a real `StringHeader*` (tag stripped). Both pointers are
    //    re-derived from the handles here, AFTER step 1.
    let key_ptr = (key_h.get_nanbox_f64().to_bits() & POINTER_MASK) as *const StringHeader;
    let obj_ptr = obj_h.get_nanbox_f64().to_bits() as *mut crate::object::ObjectHeader;
    if crate::value::addr_class::is_above_handle_band(key_ptr as usize) {
        crate::object::js_object_set_field_by_name(obj_ptr, key_ptr, closure_h.get_nanbox_f64());
    }
    obj_h.get_nanbox_f64()
}

/// Define `prototype[Symbol.asyncDispose]` as a builtin method.
pub(crate) fn install_async_dispose(
    prototype: f64,
    info: *const crate::closure::JsFunctionInfo,
    name: &str,
    enumerable: bool,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let prototype = scope.root_nanbox_f64(prototype);
    let method = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(info, 0));
    method.with_mut_ptr(|m| crate::object::set_bound_native_closure_name(m, name));
    let symbol = well_known_symbol("asyncDispose");
    unsafe {
        define_symbol_data_property(
            prototype.get_nanbox_f64(),
            crate::value::js_nanbox_pointer(symbol as i64),
            method.with_mut_ptr::<crate::closure::ClosureHeader, _>(|m| {
                crate::value::js_nanbox_pointer(m as i64)
            }),
        );
    }
    set_symbol_property_attrs(
        crate::value::js_nanbox_get_pointer(prototype.get_nanbox_f64()) as usize,
        symbol as usize,
        crate::object::PropertyAttrs::new(true, enumerable, true),
    );
}
