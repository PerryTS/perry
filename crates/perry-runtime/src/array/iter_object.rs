//! #321 (effect `ManagedRuntime` / `Exit.all`): a real array iterator
//! object so a value-level `arr[Symbol.iterator]()` / `arr.values()` /
//! `arr.keys()` / `arr.entries()` call returns a `.next()`-bearing
//! iterator (matching Node), not an eager array clone.
//!
//! Background: Perry's `for...of` over an array is special-cased to an
//! indexed length/[i] loop, and codegen's `Expr::ArrayValues` fast path
//! materializes `arr.values()` as a plain array clone. That covers the
//! common cases. But when an array's `[Symbol.iterator]` is invoked
//! dynamically through the runtime dispatch tower (`js_native_call_method`)
//! — e.g. effect's `Chunk[Symbol.iterator]()` delegates to
//! `backing.array[Symbol.iterator]()`, and `Array.from(chunk)` /
//! `Arr.reduce` then drive `.next()` on the result — the pre-fix tower had
//! no `values`/`keys`/`entries`/`@@iterator` arm, so the call fell through
//! to the object-field scan and returned `undefined`. `Array.from(undefined)`
//! yields nothing (or undefined elements), which surfaced downstream as
//! `Cannot read properties of undefined (reading '_tag')` in effect's
//! `exitZipWith`.
//!
//! Representation mirrors `buffer/iter.rs`: a regular `ObjectHeader` with a
//! dedicated `ARRAY_ITERATOR_CLASS_ID`. Field 0 holds the backing array
//! (NaN-boxed pointer, so the object scanner keeps it alive), field 1 the
//! cursor index, field 2 the iterator kind. Dispatch lives in
//! `object/native_call_method.rs` via the class-id check next to the
//! Buffer iterator one.

use super::*;
use crate::collection_iter_object::{BACKING_FIELD, CURSOR_FIELD, KIND_FIELD};
use crate::object::{ObjectHeader, js_object_alloc, js_object_get_field, js_object_set_field};
use crate::value::{JSValue, TAG_UNDEFINED, js_nanbox_get_pointer, js_nanbox_pointer};

/// Class id reserved for array iterators. Sits adjacent to the Buffer
/// iterator id (0xFFFF0005) in the 0xFFFF prefix reserved for
/// runtime-defined classes.
pub use perry_abi::ARRAY_ITERATOR_CLASS_ID;

/// Iterator kind tags — matches the i32 stored in field 2.
const KIND_VALUES: i32 = perry_abi::ITERATOR_KIND_VALUES;
const KIND_KEYS: i32 = perry_abi::ITERATOR_KIND_KEYS;
const KIND_ENTRIES: i32 = perry_abi::ITERATOR_KIND_ENTRIES;
/// Values iterator over a live Arguments exotic object. Unlike an Array
/// iterator this reads `length` and each indexed property from the Arguments
/// object on every step, so mutations made before exhaustion are observable.
const KIND_ARGUMENTS_VALUES: i32 = 4;
/// Values iterator over an Array Proxy. The backing field stores the proxy's
/// NaN-boxed registry id rather than an `ArrayHeader` pointer; `.next()` uses
/// live `LengthOfArrayLike` / `Get` operations so proxy traps and mutations are
/// observed with the same timing as `%ArrayIteratorPrototype%.next`.
const KIND_PROXY_VALUES: i32 = 5;
/// Keys / entries iterators over a Proxy or a non-Array array-like object.
/// Like `KIND_PROXY_VALUES`, the backing field holds the NaN-boxed receiver
/// and `.next()` reads `LengthOfArrayLike` / `Get` live on every step.
const KIND_PROXY_KEYS: i32 = 6;
const KIND_PROXY_ENTRIES: i32 = 7;

/// The iterator kinds whose backing is read through `[[Get]]`.
fn reads_generic_backing(kind: i32) -> bool {
    matches!(
        kind,
        KIND_PROXY_VALUES | KIND_PROXY_KEYS | KIND_PROXY_ENTRIES
    )
}

/// Clean a NaN-boxed array pointer to a raw `*mut ArrayHeader`, or null.
fn unbox_array_ptr(value: f64) -> *mut ArrayHeader {
    let raw = js_nanbox_get_pointer(value);
    if raw < (crate::gc::GC_HEADER_SIZE as i64 + 0x1000) {
        return std::ptr::null_mut();
    }
    raw as *mut ArrayHeader
}

unsafe fn alloc_iterator_backing(backing: f64, kind: i32) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    // The iterator allocation and the lazy prototype bootstrap can both
    // collect. Keep the incoming backing and the new iterator relocatable.
    let backing_h = scope.root_nanbox_f64(backing);
    // Fields 3/4 hold the sqlite statement epoch pair.
    let obj_h = scope.root_raw_mut_ptr(js_object_alloc(ARRAY_ITERATOR_CLASS_ID, 5));
    // Field 0: backing array (NaN-boxed pointer so the GC scanner keeps it).
    obj_h.with_mut_ptr(|obj| {
        js_object_set_field(
            obj,
            BACKING_FIELD,
            JSValue::from_bits(backing_h.get_nanbox_f64().to_bits()),
        )
    });
    // Field 1: cursor index, starts at 0.
    obj_h.with_mut_ptr(|obj| js_object_set_field(obj, CURSOR_FIELD, JSValue::number(0.0)));
    // Field 2: iterator kind.
    obj_h.with_mut_ptr(|obj| js_object_set_field(obj, KIND_FIELD, JSValue::number(kind as f64)));
    // Fields 3/4: the `node:sqlite` epoch pair, unused by every other kind.
    obj_h.with_mut_ptr(|obj| js_object_set_field(obj, 3, JSValue::undefined()));
    obj_h.with_mut_ptr(|obj| js_object_set_field(obj, 4, JSValue::undefined()));
    // Link `[[Prototype]]` to the shared `%ArrayIteratorPrototype%` singleton so
    // `Object.getPrototypeOf(it)` and the inherited `.next` read resolve.
    obj_h
        .with_mut_ptr(|obj| crate::object::attach_iterator_prototype(obj, ARRAY_ITERATOR_CLASS_ID));
    obj_h.with_mut_ptr::<ObjectHeader, _>(|obj| js_nanbox_pointer(obj as i64))
}

unsafe fn alloc_iterator(arr_ptr: *mut ArrayHeader, kind: i32) -> f64 {
    alloc_iterator_backing(js_nanbox_pointer(arr_ptr as i64), kind)
}

/// One step of an array-like iterator whose backing is a typed array or a
/// byte-indexed byte cell (`Uint8Array`, `Buffer`), the backing of
/// [`typed_view_iter`]: `LengthOfArrayLike(view)` and `Get(view, idx)` read in
/// one direct access of the cell. `Some(undefined)` when `idx` is at or past
/// the view's length now (0 once detached or out of bounds): a view's element
/// is never `undefined`; `Some(element)` otherwise. `None` for every other
/// backing (a Proxy, an object) and for a cell the direct read declines (a
/// BigInt kind, a native arena view): those take the generic `al_length` /
/// `al_get`. Neither read runs code nor allocates, and byte cells do not move.
#[inline]
fn view_step(backing: f64, idx: u32) -> Option<f64> {
    let v = JSValue::from_bits(backing.to_bits());
    if !v.is_pointer() {
        return None;
    }
    let addr = v.as_pointer::<u8>() as usize;
    if addr < 0x10000 {
        return None;
    }
    let cell = crate::buffer::header::ByteCell::admit(addr)?;
    if crate::gc::is_typed_array_type(cell.obj_type()) {
        let ta = crate::byte_cell_support::TypedArrayCell::of_cell(cell)?;
        return crate::typedarray_hook_slots::typed_array_fast_index_get_cell(ta, idx as f64);
    }
    if idx > i32::MAX as u32 || !crate::buffer::is_byte_indexed_buffer(addr) {
        return None;
    }
    Some(crate::buffer::js_buffer_index_get_value(
        addr as *const crate::buffer::BufferHeader,
        idx as i32,
    ))
}

/// `%TypedArray%.prototype.values` / `keys` / `entries` (ECMA-262 23.2.3.37,
/// 23.2.3.19, 23.2.3.7) of the typed array, `Uint8Array` byte cell or `Buffer`
/// `view`: CreateArrayIterator over the view itself. The array-like kinds read
/// `LengthOfArrayLike` and `Get` at every `.next()`, and both read a view
/// through its own length and elements ([`view_step`]), so a write ahead of
/// the cursor is seen; no copy of the elements is made.
/// `which`: 0 values, 1 keys, 2 entries.
pub(crate) fn typed_view_iter(view: f64, which: u8) -> f64 {
    let addr = JSValue::from_bits(view.to_bits()).as_pointer::<u8>() as usize;
    unsafe { crate::buffer::store::validated_length(addr) };
    let kind = match which {
        1 => KIND_PROXY_KEYS,
        2 => KIND_PROXY_ENTRIES,
        _ => KIND_PROXY_VALUES,
    };
    unsafe { alloc_iterator_backing(view, kind) }
}

/// `arr.values()` iterator — yields each element value.
pub fn array_values_iter(arr_f64: f64) -> f64 {
    if let Some(receiver) = super::generic::generic_arraylike_receiver(arr_f64) {
        return unsafe { alloc_iterator_backing(receiver, KIND_PROXY_VALUES) };
    }
    let arr_ptr = unbox_array_ptr(arr_f64);
    if arr_ptr.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    unsafe { alloc_iterator(arr_ptr, KIND_VALUES) }
}

/// `arr.keys()` iterator — yields each index `0..length`.
pub fn array_keys_iter(arr_f64: f64) -> f64 {
    if let Some(receiver) = super::generic::generic_arraylike_receiver(arr_f64) {
        return unsafe { alloc_iterator_backing(receiver, KIND_PROXY_KEYS) };
    }
    let arr_ptr = unbox_array_ptr(arr_f64);
    if arr_ptr.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    unsafe { alloc_iterator(arr_ptr, KIND_KEYS) }
}

/// `arr.entries()` iterator — yields `[index, value]` pairs.
pub fn array_entries_iter(arr_f64: f64) -> f64 {
    if let Some(receiver) = super::generic::generic_arraylike_receiver(arr_f64) {
        return unsafe { alloc_iterator_backing(receiver, KIND_PROXY_ENTRIES) };
    }
    let arr_ptr = unbox_array_ptr(arr_f64);
    if arr_ptr.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    unsafe { alloc_iterator(arr_ptr, KIND_ENTRIES) }
}

/// `arguments[Symbol.iterator]()` — a live Array-style values iterator over an
/// Arguments exotic object. Snapshotting to an Array here loses the specified
/// expansion/truncation behavior before exhaustion.
pub fn arguments_values_iter(obj: *const ObjectHeader) -> f64 {
    if obj.is_null() || !crate::object::is_arguments_object(obj) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    unsafe { alloc_iterator_backing(js_nanbox_pointer(obj as i64), KIND_ARGUMENTS_VALUES) }
}

// ---------------------------------------------------------------------------
// #2384: C-ABI entry points for codegen's `Expr::ArrayValues`/`ArrayKeys`/
// `ArrayEntries` fast path. These build a real `.next()`-bearing iterator
// OBJECT (not an eager materialized array), so a value-level
// `const e = arr.entries(); e.next().value` matches Node. Spread
// (`js_array_clone`) and the runtime default-iterator (`js_for_of_to_array`)
// already detect `ARRAY_ITERATOR_CLASS_ID` and drive `.next()`, so
// `[...arr.entries()]` / `for...of` / `Array.from(arr.entries())` keep working.
//
// They take a RAW array pointer (codegen passes the handle through
// `unbox_to_i64`) and return the RAW iterator-object pointer as i64; the
// caller NaN-boxes it via `nanbox_pointer_inline`.

unsafe fn receiver_obj_type(arr: *const ArrayHeader) -> u8 {
    crate::value::addr_class::try_read_gc_header(arr as usize).map_or(0, |h| h.obj_type)
}

unsafe fn fs_dir_entries_iter_obj(arr: *const ArrayHeader, kind: i32) -> Option<i64> {
    if kind != KIND_ENTRIES || crate::gc_type_is_not_object!(receiver_obj_type(arr)) {
        return None;
    }
    let obj = arr as *const crate::object::ObjectHeader;
    if (*obj).class_id != crate::fs::CLASS_ID_FS_DIR {
        return None;
    }
    let key = crate::string::js_string_from_bytes(b"entries".as_ptr(), b"entries".len() as u32);
    let method = crate::object::js_object_get_field_by_name(obj, key);
    if method.is_undefined() {
        return None;
    }
    let method_f64 = f64::from_bits(method.bits());
    let method_ptr = crate::value::js_nanbox_get_pointer(method_f64);
    if method_ptr == 0 || !crate::closure::is_closure_ptr(method_ptr as usize) {
        return None;
    }
    let result = crate::closure::js_closure_call0(
        method_ptr as *const _,
        crate::closure::plain_call_receiver(),
    );
    let result_ptr = crate::value::js_nanbox_get_pointer(result);
    (result_ptr != 0).then_some(result_ptr)
}

unsafe fn array_iter_obj_raw(arr: *const ArrayHeader, kind: i32) -> i64 {
    let cleaned = clean_arr_ptr(arr);
    if let Some(iter) = fs_dir_entries_iter_obj(cleaned, kind) {
        return iter;
    }
    // #2384's iterator OBJECT is Array-scoped. A Map or Set reaches the codegen
    // `.entries()`/`.keys()`/`.values()` catch-all when its static type is lost
    // (`any`-typed Map/Set — effect's `FiberRefs.diff`, #321). Those keep the
    // existing eager materialization, which `js_array_{entries,keys,values}`
    // route to the correct Map/Set iterator — building an array-iterator over a
    // Map/Set buffer would reinterpret it as `[index, value]` garbage. Genuine
    // arrays (incl. `GC_TYPE_LAZY_ARRAY`) and everything else get the real
    // iterator object.
    let t = receiver_obj_type(cleaned);
    if t == crate::gc::GC_TYPE_MAP || t == crate::gc::GC_TYPE_SET {
        let materialized = match kind {
            KIND_KEYS => crate::array::js_array_keys(arr),
            KIND_VALUES => crate::array::js_array_values(arr),
            _ => crate::array::js_array_entries(arr),
        };
        return materialized as i64;
    }
    let nanboxed = alloc_iterator(cleaned as *mut ArrayHeader, kind);
    js_nanbox_get_pointer(nanboxed)
}

/// #3148/#8140: materialize a %TypedArray% *or* Buffer-backed `Uint8Array`
/// receiver to a plain Array (element-typed reads) before building the iterator
/// object, so `int32arr.values()` / `.keys()` / `.entries()` yield the numeric
/// elements rather than the raw byte buffer reinterpreted as f64.
///
/// **This MUST stay above `array_iter_obj_raw`**, which opens with
/// `clean_arr_ptr`. Since #8041 that funnel returns null for every *tracked*
/// non-`GC_TYPE_ARRAY` allocation, and `buffer_alloc` stamps `GC_TYPE_BUFFER`
/// through `arena_alloc_gc_old` — so a Buffer receiver is nulled exactly as a
/// `GC_TYPE_TYPED_ARRAY` one is, and every branch below that funnel (including
/// its own Map/Set arm) is unreachable for it: `u8.values()`, `.keys()` and `.entries()`
/// would all yield nothing.
///
/// Perry's `new Uint8Array([…])` is a `BufferHeader`, not a
/// `TypedArrayHeader` (`buffer::js_uint8array_new`), so it is absent from the
/// typed-array registry and `lookup_typed_array_kind` never answers for it.
/// That is the same registry gap `buffer_receiver_as_uint8_typed_array`
/// documents for `sort`/`with`/`toSorted`/`toReversed`; here the plain-array
/// materialization the typed-array arm already performs is the natural answer,
/// so no `TypedArrayHeader` copy is needed.
///
/// `ArrayBuffer` / `SharedArrayBuffer` / `DataView` are deliberately excluded:
/// none has `%TypedArray%.prototype`, so node throws
/// `… is not a function` rather than answering elements, and routing them here
/// would invent an iterator node does not have.
///
/// Receiver-tag gated with the #7765 idiom (`js_array_get_f64`, and #8130's
/// `collection_foreach_reroute`): an ordinary array is excluded by one
/// already-warm GC-header byte and reaches NEITHER registry, so `lookup_typed_array_kind`
/// is not asked for it. The registries remain the layout proof for everything else.
#[inline]
fn typed_array_iter_arr(arr: *const ArrayHeader) -> *const ArrayHeader {
    if crate::gc_type_is_array!(crate::array::array_receiver_gc_tag(arr).0) {
        return arr;
    }
    let addr = arr as usize;
    if crate::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some() {
        return crate::typedarray_hook_slots::typed_array_to_array(
            arr as *const crate::typedarray_hook_slots::TypedArrayHeader,
        ) as *const ArrayHeader;
    }
    if crate::buffer::is_registered_buffer(addr)
        && !crate::buffer::is_any_array_buffer(addr)
        && !crate::buffer::is_data_view(addr)
    {
        return crate::buffer::buffer_to_array(addr as *const crate::buffer::BufferHeader)
            as *const ArrayHeader;
    }
    arr
}

/// `%TypedArray%.prototype.values/keys/entries` begin with `ValidateTypedArray`
/// (spec step 1). When the receiver is a `%TypedArray%.prototype` object itself
/// — `Int8Array.prototype.entries()` / `TypedArray.prototype.values()` — it is
/// NOT a real typed array, so the call must throw a `TypeError`. Codegen lowers
/// `recv.entries()` to the eager `Expr::ArrayEntries` fast path (these C-ABI
/// helpers) regardless of the receiver's static type, so the brand check has to
/// live here rather than in the dynamic dispatch tower.
#[cold]
/// `Array.prototype.{entries,keys,values}` begin with `ToObject(this value)`
/// (ECMA-262 §23.1.3), which throws a TypeError for `undefined` / `null`. The
/// codegen `Expr::Array{Entries,Keys,Values}` lowering unboxes the receiver via
/// `& POINTER_MASK`, so a `null`/`undefined` `this` arrives as the sentinel
/// address `2` / `1` (real heap arrays are always ≥ 0x1000). Throw there instead
/// of silently materializing an empty iterator. (test262
/// Array.prototype.{entries,keys,values}/{return-abrupt-from-this,this-val-non-obj-coercible}.)
unsafe fn throw_non_coercible_this(method: &str) -> ! {
    let _ = method;
    let msg = "Cannot convert undefined or null to object";
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(s));
}

#[inline]
unsafe fn guard_coercible_this(arr: *const ArrayHeader, method: &str) {
    let a = arr as usize;
    if a == 1 || a == 2 {
        throw_non_coercible_this(method);
    }
}

unsafe fn throw_if_typed_array_proto(arr: *const ArrayHeader, method: &str) {
    if crate::object::is_typed_array_prototype(arr as usize) {
        let msg = format!("Method %TypedArray%.prototype.{method} called on incompatible receiver");
        let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::type_error(s));
    }
}

/// If `arr` (the already-unwrapped receiver pointer from the
/// `Expr::Array{Values,Keys,Entries}` fold) is actually a Map/Set — registered
/// directly OR a `class X extends Map|Set` instance carrying the hidden backing
/// collection — return the matching COLLECTION iterator object instead of
/// treating it as an array. The any-typed `.values()/.keys()/.entries()` fold
/// (`array_only_methods.rs`, #597) routes every dynamic-receiver call through
/// `js_array_*_iter_obj`; without this a Map/Set (or subclass) receiver was
/// iterated as a (non-)array and yielded an EMPTY iterator — NestJS's
/// `[...modulesContainer.values()]` (a `class ModulesContainer extends Map`)
/// returned 0 entries, so the injector never instantiated controllers/providers
/// and route handlers saw a field-less stub `this` (#wall14). `kind`: 0 =
/// values, 1 = keys, 2 = entries.
unsafe fn collection_iter_obj_for_receiver(arr: *const ArrayHeader, kind: u8) -> Option<i64> {
    let raw = arr as usize;
    if raw < 0x10000 {
        return None;
    }
    // Web Fetch collection handles (Headers / FormData / URLSearchParams) are
    // fetch-band ids, not heap `ArrayHeader`s. An any-typed
    // `.keys()`/`.entries()`/`.values()` on such a handle — the static type
    // erased through an object property or destructure, e.g. an SDK
    // auth-header wrapper's `{ values: Headers }` consumed via
    // `let { values: z } = wrapper; ...z.entries()` — folds to
    // `Expr::Array{Keys,Entries,Values}` (perry-hir #597 any-typed catch-all)
    // and lands here. Reading the handle id as an `ArrayHeader` yields an
    // empty iterator; route through the dynamic method dispatch instead so it
    // reaches the stdlib fetch handlers (`js_headers_{keys,entries,values}`,
    // which return a materialized, iterable array). A fetch handle that lacks
    // the requested iterator method (Response / Request / Blob) returns
    // `undefined`; fall through to the empty-array path then.
    if (crate::value::addr_class::FETCH_HANDLE_BAND_START
        ..crate::value::addr_class::FETCH_HANDLE_BAND_END)
        .contains(&raw)
    {
        let recv = f64::from_bits(JSValue::pointer(arr as *const u8).bits());
        let method: &[u8] = match kind {
            1 => b"keys",
            2 => b"entries",
            _ => b"values",
        };
        let result = crate::object::js_native_call_method(
            recv,
            method.as_ptr() as *const i8,
            method.len(),
            std::ptr::null(),
            0,
        );
        let rv = JSValue::from_bits(result.to_bits());
        if !rv.is_undefined() && !rv.is_null() {
            let ptr = (result.to_bits() & 0x0000_FFFF_FFFF_FFFF) as i64;
            if ptr != 0 {
                return Some(ptr);
            }
        }
        return None;
    }
    if crate::map::is_registered_map(raw) {
        let m = raw as *const crate::map::MapHeader;
        return Some(match kind {
            1 => crate::collection_iter_object::js_map_keys_iter_obj(m),
            2 => crate::collection_iter_object::js_map_entries_iter_obj(m),
            _ => crate::collection_iter_object::js_map_values_iter_obj(m),
        });
    }
    if crate::set::is_registered_set(raw) {
        let s = raw as *const crate::set::SetHeader;
        return Some(match kind {
            1 => crate::collection_iter_object::js_set_keys_iter_obj(s),
            2 => crate::collection_iter_object::js_set_entries_iter_obj(s),
            _ => crate::collection_iter_object::js_set_values_iter_obj(s),
        });
    }
    // Native URLSearchParams (ordinary heap object, entries-slot-leading shape —
    // NOT a fetch-band handle): the #597 any-typed fold lands here too, e.g.
    // `const sp = new URL(u).searchParams; sp.entries()` where `sp`'s static
    // type erased to Any. Reading the params object as an `ArrayHeader`
    // yielded an EMPTY iterator. Answer with its URLSearchParams Iterator of
    // the requested kind.
    {
        let obj = raw as *mut crate::object::ObjectHeader;
        if crate::url_hooks::shape_is_url_search_params(obj) {
            let iter = crate::url_hooks::url_search_params_iterator(
                obj,
                match kind {
                    1 => crate::url_hooks::USP_ITER_KEYS,
                    2 => crate::url_hooks::USP_ITER_ENTRIES,
                    _ => crate::url_hooks::USP_ITER_VALUES,
                },
            );
            let ptr = (iter.to_bits() & crate::value::POINTER_MASK) as i64;
            if ptr != 0 {
                return Some(ptr);
            }
        }
    }
    // `class X extends Map|Set` instance — probe the hidden backing field via
    // the reconstructed NaN-boxed pointer value.
    let boxed = f64::from_bits(JSValue::pointer(arr as *const u8).bits());
    match crate::object::map_set_subclass::subclass_backing_of(boxed) {
        Some(crate::object::map_set_subclass::CollectionBacking::Map(m)) => Some(match kind {
            1 => crate::collection_iter_object::js_map_keys_iter_obj(
                m as *const crate::map::MapHeader,
            ),
            2 => crate::collection_iter_object::js_map_entries_iter_obj(
                m as *const crate::map::MapHeader,
            ),
            _ => crate::collection_iter_object::js_map_values_iter_obj(
                m as *const crate::map::MapHeader,
            ),
        }),
        Some(crate::object::map_set_subclass::CollectionBacking::Set(s)) => Some(match kind {
            1 => crate::collection_iter_object::js_set_keys_iter_obj(
                s as *const crate::set::SetHeader,
            ),
            2 => crate::collection_iter_object::js_set_entries_iter_obj(
                s as *const crate::set::SetHeader,
            ),
            _ => crate::collection_iter_object::js_set_values_iter_obj(
                s as *const crate::set::SetHeader,
            ),
        }),
        None => None,
    }
}

/// Receiver router for the any-typed `.values()/.keys()/.entries()` fold
/// (#597). Codegen passes the receiver's FULL NaN-box bits (bitcast, no
/// 48-bit mask) so a non-pointer receiver stays distinguishable from a heap
/// address. Before this, a Web Streams handle id (then a raw numeric f64,
/// band `0x100000+`, #1545) was masked to `(id - 2^20) * 2^32`; once the id
/// offset crossed 512 that "address" passed the macOS 2 TB heap floor and
/// the registry shape probes dereferenced unmapped memory (the gscmaster
/// request-12 SIGSEGV family; on Linux the 0x1000 floor makes low ids probe
/// low memory immediately). Raw heap pointers — runtime-internal callers
/// and objects compiled before the codegen change — arrive with top16 == 0
/// and keep the legacy path bit-for-bit.
enum IterReceiver {
    Ptr(*const ArrayHeader),
    Done(i64),
}

unsafe fn route_iter_obj_receiver(arr: *const ArrayHeader, kind: u8) -> IterReceiver {
    let bits = arr as u64;
    let top16 = bits >> 48;
    if top16 == 0 {
        // Runtime-internal callers (and objects from pre-change codegen)
        // pass raw heap pointers here. `0.0` and denormal-range doubles
        // share the untagged shape — only a plausible heap address may be
        // treated as a pointer, so `(0 as any).entries()` reaches the
        // TypeError below instead of dereferencing null (#6599 review).
        if crate::value::addr_class::is_plausible_heap_addr(bits as usize) {
            return IterReceiver::Ptr(arr);
        }
    }
    // A Web Streams handle (a `POINTER_TAG` registry id) owns the requested
    // method — route it through the dynamic dispatch that reaches the stdlib
    // stream arms (`js_readable_stream_values` returns a heap iterator
    // object, so the pointer extraction below is sound).
    if crate::object::stream_handle_id(f64::from_bits(bits))
        .is_some_and(|id| crate::object::stream_handle_probe().is_some_and(|probe| probe(id)))
    {
        let method: &[u8] = match kind {
            1 => b"keys",
            2 => b"entries",
            _ => b"values",
        };
        let result = crate::object::js_native_call_method(
            f64::from_bits(bits),
            method.as_ptr() as *const i8,
            method.len(),
            std::ptr::null(),
            0,
        );
        let rv = JSValue::from_bits(result.to_bits());
        if !rv.is_undefined() && !rv.is_null() {
            let ptr = (result.to_bits() & 0x0000_FFFF_FFFF_FFFF) as i64;
            if ptr != 0 {
                return IterReceiver::Done(ptr);
            }
        }
    }
    let masked = (bits & 0x0000_FFFF_FFFF_FFFF) as *const ArrayHeader;
    if top16 == 0x7FFD {
        return IterReceiver::Ptr(masked);
    }
    if top16 == 0x7FFC {
        // undefined (1) / null (2): keep the small payload so
        // `guard_coercible_this` renders its coercibility TypeError.
        // Booleans (3/4) are ordinary non-iterable primitives and take the TypeError below (#6599).
        let payload = masked as usize;
        if payload == 1 || payload == 2 {
            return IterReceiver::Ptr(masked);
        }
    }
    // Any other primitive receiver (number, string, int32, bigint) does not
    // own these methods — spec TypeError, as Node throws. The old masked
    // path either dereferenced the primitive's bits as an ArrayHeader (UB)
    // or iterated garbage.
    let method_str = match kind {
        1 => "keys",
        2 => "entries",
        _ => "values",
    };
    crate::error::js_throw_type_error_not_a_function(
        std::ptr::null(),
        0,
        method_str.as_ptr(),
        method_str.len(),
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_values_iter_obj(arr: *const ArrayHeader) -> i64 {
    unsafe {
        let arr = match route_iter_obj_receiver(arr, 0) {
            IterReceiver::Ptr(p) => p,
            IterReceiver::Done(it) => return it,
        };
        if let Some(it) = collection_iter_obj_for_receiver(arr, 0) {
            return it;
        }
        guard_coercible_this(arr, "values");
        throw_if_typed_array_proto(arr, "values");
        array_iter_obj_raw(typed_array_iter_arr(arr), KIND_VALUES)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_keys_iter_obj(arr: *const ArrayHeader) -> i64 {
    unsafe {
        let arr = match route_iter_obj_receiver(arr, 1) {
            IterReceiver::Ptr(p) => p,
            IterReceiver::Done(it) => return it,
        };
        if let Some(it) = collection_iter_obj_for_receiver(arr, 1) {
            return it;
        }
        guard_coercible_this(arr, "keys");
        throw_if_typed_array_proto(arr, "keys");
        array_iter_obj_raw(typed_array_iter_arr(arr), KIND_KEYS)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_entries_iter_obj(arr: *const ArrayHeader) -> i64 {
    unsafe {
        let arr = match route_iter_obj_receiver(arr, 2) {
            IterReceiver::Ptr(p) => p,
            IterReceiver::Done(it) => return it,
        };
        if let Some(it) = collection_iter_obj_for_receiver(arr, 2) {
            return it;
        }
        guard_coercible_this(arr, "entries");
        throw_if_typed_array_proto(arr, "entries");
        array_iter_obj_raw(typed_array_iter_arr(arr), KIND_ENTRIES)
    }
}

// #7564: `build_iter_result` lived here, rooted by #7475 but still allocating
// the two key strings and the keys array on EVERY call — and minting a fresh
// shape id per call, because `layout_for_keys_ensure` keys the shape table on
// the keys array's address. Both constructors now come from the single
// `crate::iter_result` implementation, which shares one keys array (and so one
// shape) per key order per thread and allocates only the result object.
use crate::iter_result::make_iter_result;

unsafe fn make_pair_array(idx: u32, value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value_h = scope.root_nanbox_f64(value);
    let pair_h = scope.root_raw_mut_ptr(crate::array::js_array_alloc(2));
    pair_h.with_mut_ptr(|pair: *mut ArrayHeader| {
        (*pair).length = 2;
        crate::array::store_array_slot(pair, 0, (idx as f64).to_bits());
        crate::array::store_array_slot(pair, 1, value_h.get_nanbox_u64());
    });
    pair_h.with_mut_ptr(|pair: *mut ArrayHeader| js_nanbox_pointer(pair as i64))
}

/// Dispatch `.next()` / `[Symbol.iterator]()` on an array iterator object.
/// Routed from `js_native_call_method`'s class-id check.
pub unsafe fn dispatch_array_iterator_method(
    iter_obj: *mut ObjectHeader,
    method_name: &str,
) -> f64 {
    dispatch_array_iterator_method_inner(
        iter_obj,
        method_name,
        true,
        crate::iter_result::IterResultTarget::Object,
    )
}

/// The step of an iterator over an Array that has elements left, read and
/// advanced in its own slots. `false`, with nothing written, leaves the step to
/// the general advance.
unsafe fn step_in_slots(
    iter_obj: *mut ObjectHeader,
    out: *mut crate::iter_result::IteratorStep,
) -> bool {
    let Some(slots) =
        crate::collection_iter_object::inline_iterator_slots(iter_obj, KIND_FIELD + 1)
    else {
        return false;
    };
    let backing = f64::from_bits(*slots.add(BACKING_FIELD as usize));
    let kind = f64::from_bits(*slots.add(KIND_FIELD as usize)) as i32;
    if !matches!(kind, KIND_VALUES | KIND_KEYS | KIND_ENTRIES)
        || !JSValue::from_bits(backing.to_bits()).is_pointer()
    {
        return false;
    }
    let array = super::honest_word::array_arg_of_value(backing);
    let idx = f64::from_bits(*slots.add(CURSOR_FIELD as usize)) as u32;
    if idx >= crate::array::js_array_length(array) {
        return false;
    }
    // GC_STORE_AUDIT(POINTER_FREE): the cursor, a Number over a Number.
    *slots.add(CURSOR_FIELD as usize) = JSValue::number((idx + 1) as f64).bits();
    // An element read may run a getter and collect: nothing read before it is
    // used after.
    let item = match kind {
        KIND_KEYS => idx as f64,
        KIND_VALUES => crate::array::js_array_get_f64(array, idx),
        _ => make_pair_array(idx, crate::array::js_array_get_f64(array, idx)),
    };
    // GC_STORE_AUDIT(STACK): the native result sink is a caller-frame local.
    (*out).value = item;
    (*out).done = false;
    true
}

/// Compiled consumers use the same advance with a native result sink.
pub(crate) unsafe fn dispatch_array_iterator_step(
    iter_obj: *mut ObjectHeader,
    out: *mut crate::iter_result::IteratorStep,
) {
    if step_in_slots(iter_obj, out) {
        return;
    }
    dispatch_array_iterator_method_inner(
        iter_obj,
        "next",
        false,
        crate::iter_result::IterResultTarget::Step(out),
    );
}

/// Builtin advance only — the canonical prototype thunk's entry (#9019):
/// `%ArrayIteratorPrototype%.next.call(it)` (or a pre-patch `.bind(it)`)
/// runs the builtin algorithm even when the instance carries an own patched
/// `next`, or a patch delegating to the bound original would re-enter
/// itself forever.
pub(crate) unsafe fn dispatch_array_iterator_method_builtin(
    iter_obj: *mut ObjectHeader,
    method_name: &str,
) -> f64 {
    dispatch_array_iterator_method_inner(
        iter_obj,
        method_name,
        false,
        crate::iter_result::IterResultTarget::Object,
    )
}

unsafe fn dispatch_array_iterator_method_inner(
    iter_obj: *mut ObjectHeader,
    method_name: &str,
    honor_override: bool,
    target: crate::iter_result::IterResultTarget,
) -> f64 {
    // #7475: the raw `iter_obj` parameter is not a GC root, and this function
    // allocates in several places — `js_object_set_field` (shape transition /
    // storage growth), `make_pair_array`, and the two result constructors. A
    // copying minor landing in any of those windows moves the iterator and
    // leaves the parameter naming retired from-space. Root it once and read
    // the CURRENT address through `iter_obj()` at every use, so no pre-
    // collection copy is nameable.
    let scope = crate::gc::RuntimeHandleScope::new();
    let iter_h = scope.root_nanbox_f64(js_nanbox_pointer(iter_obj as i64));
    let iter_obj = || js_nanbox_get_pointer(iter_h.get_nanbox_f64()) as *mut ObjectHeader;

    // Field 2: iterator kind.
    let kind = f64::from_bits(js_object_get_field(iter_obj(), KIND_FIELD).bits()) as i32;
    let done_value = JSValue::undefined;
    let result_order = crate::iter_result::IterResultOrder::ValueDone;
    match method_name {
        "next" => {
            if honor_override {
                if let Some(result) = crate::object::call_overridden_iterator_next(
                    iter_obj(),
                    ARRAY_ITERATOR_CLASS_ID,
                ) {
                    return result;
                }
            }
            // Field 0: backing array pointer (NaN-boxed).
            let backing_field = js_object_get_field(iter_obj(), BACKING_FIELD);
            let backing_f64 = f64::from_bits(backing_field.bits());
            // Iterators clear their backing array at exhaustion.
            if JSValue::from_bits(backing_f64.to_bits()).is_undefined() {
                return crate::iter_result::emit_iter_result(
                    target,
                    result_order,
                    done_value(),
                    true,
                );
            }
            let backing_ptr = js_nanbox_get_pointer(backing_f64);
            // Field 1: current index.
            let idx_field = js_object_get_field(iter_obj(), CURSOR_FIELD);
            let idx = f64::from_bits(idx_field.bits()) as u32;

            // A view backing answers its length and element in one read.
            let view_elem = if reads_generic_backing(kind) {
                view_step(backing_f64, idx)
            } else {
                None
            };
            let len = if let Some(elem) = view_elem {
                if elem.to_bits() == TAG_UNDEFINED {
                    idx
                } else {
                    idx.saturating_add(1)
                }
            } else if kind == KIND_ARGUMENTS_VALUES {
                crate::object::arguments_object_length(backing_ptr as *const ObjectHeader)
            } else if reads_generic_backing(kind) {
                super::generic::al_length(backing_f64).clamp(0, u32::MAX as i64) as u32
            } else if backing_ptr == 0 {
                0
            } else {
                crate::array::js_array_length(super::honest_word::array_arg_of_value(backing_f64))
            };

            if idx >= len {
                // A failed indexed read can also mean the view became invalid
                // since iterator creation. Only a live view is exhausted.
                if reads_generic_backing(kind)
                    && JSValue::from_bits(backing_f64.to_bits()).is_pointer()
                    && crate::buffer::header::ByteCell::admit(backing_ptr as usize).is_some()
                {
                    crate::buffer::store::validated_length(backing_ptr as usize);
                }
                js_object_set_field(iter_obj(), BACKING_FIELD, JSValue::undefined());
                return crate::iter_result::emit_iter_result(
                    target,
                    result_order,
                    done_value(),
                    true,
                );
            }

            // Advance the stored cursor before computing the value so a
            // subsequent `.next()` call sees the bumped index.
            js_object_set_field(iter_obj(), CURSOR_FIELD, JSValue::number((idx + 1) as f64));

            // A view's element was read with its length, before the store,
            // and is a number: nothing to re-derive or root, unless an
            // entries pair is built around it below.
            if let Some(elem) = view_elem {
                if kind != KIND_PROXY_ENTRIES {
                    let value = if kind == KIND_PROXY_KEYS {
                        JSValue::number(idx as f64)
                    } else {
                        JSValue::from_bits(elem.to_bits())
                    };
                    return crate::iter_result::emit_iter_result(
                        target,
                        result_order,
                        value,
                        false,
                    );
                }
            }

            // #7475: the cursor store above can allocate (shape transition /
            // storage growth), so `arr_ptr` — read before it — may now name
            // from-space. Re-derive the backing array from the iterator's
            // field 0, which the collector DOES rewrite, instead of reusing
            // the pre-store copy. `iter_obj()` re-reads the iterator's own
            // address from its root for the same reason.
            let backing_f64 = f64::from_bits(js_object_get_field(iter_obj(), BACKING_FIELD).bits());
            let backing_ptr = js_nanbox_get_pointer(backing_f64) as usize;
            let elem = if let Some(elem) = view_elem {
                elem
            } else if kind == KIND_ARGUMENTS_VALUES {
                crate::object::arguments_object_index_value(backing_ptr as *const ObjectHeader, idx)
            } else if matches!(kind, KIND_KEYS | KIND_PROXY_KEYS) {
                // Keys never read the element (23.1.5.1: a getter there does
                // not run).
                f64::from_bits(TAG_UNDEFINED)
            } else if reads_generic_backing(kind) {
                super::generic::al_get(backing_f64, idx as i64)
            } else if backing_ptr == 0 {
                f64::from_bits(TAG_UNDEFINED)
            } else {
                crate::array::js_array_get_f64(
                    super::honest_word::array_arg_of_value(backing_f64),
                    idx,
                )
            };
            // A Proxy get trap can return a young heap value. Root it before
            // either pair or iterator-result construction allocates, then
            // reload through the handle at each constructor boundary.
            let elem_h = scope.root_nanbox_f64(elem);

            let value = match kind {
                KIND_VALUES | KIND_ARGUMENTS_VALUES | KIND_PROXY_VALUES => {
                    JSValue::from_bits(elem_h.get_nanbox_u64())
                }
                KIND_KEYS | KIND_PROXY_KEYS => JSValue::number(idx as f64),
                KIND_ENTRIES | KIND_PROXY_ENTRIES => {
                    let pair = make_pair_array(idx, elem_h.get_nanbox_f64());
                    JSValue::from_bits(pair.to_bits())
                }
                _ => JSValue::undefined(),
            };
            let value_h = scope.root_nanbox_u64(value.bits());
            crate::iter_result::emit_iter_result(
                target,
                result_order,
                JSValue::from_bits(value_h.get_nanbox_u64()),
                false,
            )
        }
        // Iterators are themselves iterable — `[Symbol.iterator]()` on one
        // returns the same iterator (matches Node, and lets `js_get_iterator`
        // / `for (const v of arr.values())` re-enter without a wrapper).
        "Symbol.iterator" | "@@iterator" | "values" => js_nanbox_pointer(iter_obj() as i64),
        // `return`/`throw` are part of the iterator spec; Node's array
        // iterator inherits them from %IteratorPrototype%. Return a
        // `{ value: undefined, done: true }` shape for early-exit code.
        "return" | "throw" => make_iter_result(done_value(), true),
        _ => f64::from_bits(TAG_UNDEFINED),
    }
}
