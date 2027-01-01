//! Mutating sort — default + comparator, plus the spec-ops path for exotic
//! receivers (index accessors, sparse storage, inherited prototype elements).
use super::*;
use crate::closure::ClosureHeader;

#[path = "sort_indices.rs"]
mod indices;

// ---------------------------------------------------------------------------
// SortCompare helpers shared by the dense fast paths, the exotic spec path,
// and the generic array-like engine (`object_sort`).
// ---------------------------------------------------------------------------

/// Resolved comparator state: the closure + (when shapes allow) the direct
/// 2-arg call target hoisted out of the comparison loops.
#[derive(Clone, Copy)]
pub(crate) struct ComparatorCall {
    comparator: *const ClosureHeader,
    direct: crate::closure::DirectCall2,
    method: ArraySortMethod,
}

/// The Array method a comparator sort runs for. V8 takes different steps
/// for short arrays in each (measured on Node 26.12.1): `sort` inserts every
/// element from the second one on when there are at most seven, `toSorted`
/// counts the first natural run at every length. Typed arrays ignore it.
#[derive(Clone, Copy)]
enum ArraySortMethod {
    Sort,
    ToSorted,
}

impl ArraySortMethod {
    /// Longest Array that V8 sorts by binary insertion alone, without first
    /// counting its natural run.
    fn insertion_only_up_to(self) -> usize {
        match self {
            ArraySortMethod::Sort => 7,
            ArraySortMethod::ToSorted => 1,
        }
    }
}

impl ComparatorCall {
    /// The comparator of `sort` (typed arrays ignore the method).
    pub(crate) fn new(comparator: *const ClosureHeader) -> Self {
        ComparatorCall {
            comparator,
            direct: crate::closure::DirectCall2::resolve(comparator),
            method: ArraySortMethod::Sort,
        }
    }

    /// Refresh immediately before handing off to another rooted sort phase.
    /// Collection getters can relocate the closure before comparison starts.
    pub(crate) fn current(self, handle: &crate::gc::RuntimeHandle<'_>) -> Self {
        handle.with_const_ptr(|comparator| Self { comparator, ..self })
    }

    /// `CompareArrayElements` as one number: ToNumber of the callback
    /// result, with NaN read as 0. Ordered comparisons classify every
    /// ordinary number using one set of floating-point flags; only an
    /// unordered (NaN or boxed) result needs coercion.
    ///
    /// The closure address is re-read from its root before each callback;
    /// `direct` is a static code address and remains valid across relocation.
    #[inline(always)]
    pub(crate) fn order_at(&self, comparator: *const ClosureHeader, a: f64, b: f64) -> f64 {
        let r = self
            .direct
            .call(comparator, crate::closure::plain_call_receiver(), a, b);
        // One predictable branch for every number. The answer itself must
        // stay data: when both outcomes were separate returns, LLVM turned
        // the sort's branch-free choice into a branch on the answer, which
        // random input mispredicts every other time.
        if r.is_nan() {
            order_of_non_number(r)
        } else {
            r
        }
    }

    /// Stable merge predicate: the comparator's answer for (a, b) is not
    /// above 0.
    #[inline(always)]
    pub(crate) fn less_equal_at(&self, comparator: *const ClosureHeader, a: f64, b: f64) -> bool {
        self.order_at(comparator, a, b) <= 0.0
    }
}

/// -1, 0 or 1 for a comparator result that is not an ordered number. Unary
/// plus implements abstract ToNumber, including rejection of BigInt returned
/// directly or by an object's coercion hook. Number() deliberately accepts
/// BigInt and is not the sort coercion contract. NaN counts as equal.
#[cold]
#[inline(never)]
fn order_of_non_number(r: f64) -> f64 {
    let n = unsafe { crate::value::js_dynamic_pos(r) };
    if n > 0.0 {
        1.0
    } else if n < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// ToString(value) as an owned Rust `String` for the default (no-comparator)
/// sort's lexicographic key. Fires user `toString`/`valueOf` via the runtime
/// ToString machinery.
fn sort_key_string(value: f64) -> String {
    use crate::string::StringHeader;
    use crate::value::js_jsvalue_to_string;
    if crate::JSValue::from_bits(value.to_bits()).is_pointer()
        && unsafe { crate::symbol::js_is_symbol(value) } != 0
    {
        crate::collection_iter::throw_type_error("Cannot convert a Symbol value to a string");
    }
    let str_ptr = js_jsvalue_to_string(value);
    if str_ptr.is_null() {
        return String::new();
    }
    unsafe {
        let header = &*(str_ptr as *const StringHeader);
        let bytes_ptr = (str_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        let slice = std::slice::from_raw_parts(bytes_ptr, header.byte_len as usize);
        std::str::from_utf8(slice).unwrap_or("").to_string()
    }
}

#[inline(always)]
fn is_undefined_bits(bits: u64) -> bool {
    bits == crate::value::TAG_UNDEFINED
}

/// GC-rooted view of an array's inline element storage. The header pointer
/// lives in a `RuntimeHandleScope` slot (marked AND rewritten by a moving
/// collection), and the element base is re-derived from the CURRENT header
/// address on every access. A comparator — or an accessor fired by the spec
/// ops — is user code: it can allocate → trigger a minor GC → the array is
/// swept (bare Rust locals are invisible without a conservative stack scan,
/// which production does not run) or moved (alloc-point minors can be moving
/// under the evacuation policy), and any hoisted `*mut f64` then reads or
/// writes from-space garbage. Mirrors the PR #5981 `RootedIterArray` pattern
/// in `iter_methods.rs`.
pub(crate) struct RootedArrayElems<'s> {
    handle: crate::gc::RuntimeHandle<'s>,
}

impl<'s> RootedArrayElems<'s> {
    pub(crate) fn new(scope: &'s crate::gc::RuntimeHandleScope, arr: *mut ArrayHeader) -> Self {
        Self {
            handle: scope.root_raw_mut_ptr(arr),
        }
    }

    /// The CURRENT (post-any-GC) header address.
    #[inline(always)]
    pub(crate) fn arr(&self) -> *mut ArrayHeader {
        self.handle.get_raw_mut_ptr::<ArrayHeader>()
    }

    #[inline(always)]
    pub(crate) unsafe fn get(&self, index: usize) -> f64 {
        let arr = self.arr();
        *(crate::array::array_elements_ptr(arr as *const ArrayHeader) as *const f64).add(index)
    }

    /// Barriered store (`note_array_slot`): keeps the layout side-table and
    /// the remembered set coherent even when the array is tenured mid-sort.
    #[inline(always)]
    pub(crate) unsafe fn set(&self, index: usize, value: f64) {
        note_array_slot(self.arr(), index, value.to_bits());
    }
}

/// The proof [`crate::buffer::store::store_alloc_scratch`] asks for. Only this
/// module can build one, so the two workspaces below stay the only cells born
/// without the family claim.
pub(crate) struct ScratchWorkspace(());

/// Two private `n`-word buffers, the first to sort and the second as scratch
/// (both zeroed). `f` may run user code while it uses them.
unsafe fn with_sort_workspace<T: indices::SortWord, R>(
    n: usize,
    f: impl FnOnce(&mut [T], &mut [T]) -> R,
) -> R {
    const STACK_WORDS: usize = 64;
    if n <= STACK_WORDS {
        let mut words = [T::default(); STACK_WORDS];
        let mut scratch = [T::default(); STACK_WORDS];
        return f(&mut words[..n], &mut scratch[..n]);
    }

    // JS throws bypass Rust destructors. GC-owned workspaces are reclaimed
    // even on that path; a Vec allocated before the callback would leak.
    // TypedArray payloads are pointer-free and NON-MOVABLE, so these private
    // slices remain valid across arbitrary callbacks and copying collections.
    // Keep both allocations rooted, including across allocation of the second.
    let scope = crate::gc::RuntimeHandleScope::new();
    #[cfg(perry_gc_instruments)]
    let scratch_cells = crate::wpfacts_check::family::Scratch::enter();
    let words_handle = scope.root_raw_mut_ptr(crate::buffer::store::store_alloc_scratch(
        ScratchWorkspace(()),
        T::KIND,
        n as u32,
    ));
    let scratch_handle = scope.root_raw_mut_ptr(crate::buffer::store::store_alloc_scratch(
        ScratchWorkspace(()),
        T::KIND,
        n as u32,
    ));
    #[cfg(perry_gc_instruments)]
    drop(scratch_cells);
    let words = std::slice::from_raw_parts_mut(
        words_handle.with_mut_ptr(crate::typedarray_hook_slots::data_ptr_mut) as *mut T,
        n,
    );
    let scratch = std::slice::from_raw_parts_mut(
        scratch_handle.with_mut_ptr(crate::typedarray_hook_slots::data_ptr_mut) as *mut T,
        n,
    );
    f(words, scratch)
}

/// Sort `n` plain numbers with a JS comparator. `fill` writes the input and
/// `apply` consumes the sorted numbers; neither runs user code. The buffers
/// are allocated before `fill`, so a caller reads its array through a root.
///
/// Only numbers are held across the callback. The comparator itself can move,
/// so its address is re-read from a root before every call.
#[inline(never)]
pub(crate) unsafe fn sort_numbers(
    comparator: *const ClosureHeader,
    n: usize,
    fill: &mut dyn FnMut(&mut [f64]),
    apply: &mut dyn FnMut(&[f64]),
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cmp_handle = scope.root_raw_const_ptr(comparator);
    let c = ComparatorCall::new(comparator);
    with_sort_workspace(n, |values: &mut [f64], scratch| {
        fill(values);
        crate::gc::with_stack_roots(
            [cmp_handle.get_raw_const_ptr::<ClosureHeader>() as *mut u8],
            |roots| {
                indices::sort_words(
                    values,
                    scratch,
                    #[inline(always)]
                    |a, b| roots.with_const_ptr(0, |cmp| c.less_equal_at(cmp, a, b)),
                );
            },
        );
        apply(values);
    })
}

/// [`sort_numbers`] for raw 64-bit lanes and a caller-supplied `a <= b`. The
/// words are not scanned by the collector: never pass boxed values.
#[inline(never)]
pub(crate) unsafe fn sort_lanes(
    n: usize,
    fill: &mut dyn FnMut(&mut [u64]),
    le: &mut dyn FnMut(u64, u64) -> bool,
    apply: &mut dyn FnMut(&[u64]),
) {
    with_sort_workspace(n, |lanes: &mut [u64], scratch| {
        fill(lanes);
        indices::sort_words(lanes, scratch, le);
        apply(lanes);
    })
}

/// Sort indices into the rooted source instead of moving GC values during
/// comparisons. The source is private to this sort, so callbacks can move its
/// objects but cannot mutate its slots. No copied heap value survives a call.
/// Part of the sort that calls it, which is what the check of the byte-cell births names.
#[inline(always)]
unsafe fn with_sorted_indices<R>(
    data: &RootedArrayElems<'_>,
    n: usize,
    c: &ComparatorCall,
    cmp_handle: &crate::gc::RuntimeHandle<'_>,
    apply: impl FnOnce(&mut [u32]) -> R,
) -> R {
    with_sort_workspace(n, |order, scratch| {
        sort_permutation(data, order, scratch, c, cmp_handle);
        apply(order)
    })
}

unsafe fn sort_permutation(
    data: &RootedArrayElems<'_>,
    order: &mut [u32],
    scratch: &mut [u32],
    c: &ComparatorCall,
    cmp_handle: &crate::gc::RuntimeHandle<'_>,
) {
    for (i, index) in order.iter_mut().enumerate() {
        *index = i as u32;
    }
    crate::gc::with_stack_roots(
        [
            data.arr() as *mut u8,
            cmp_handle.get_raw_const_ptr::<ClosureHeader>() as *mut u8,
        ],
        |roots| {
            indices::sort_array_words(
                order,
                scratch,
                c.method.insertion_only_up_to(),
                #[inline(always)]
                |a, b| {
                    // Each slot is bound to the shadow stack and rewritten by
                    // moving GC. Read both anew after every user-code window;
                    // no interior pointer or copied value survives a callback.
                    roots.with_const_ptr(0, |arr: *const ArrayHeader| {
                        roots.with_const_ptr(1, |comparator: *const ClosureHeader| {
                            let elements = crate::array::array_elements_ptr(arr) as *const f64;
                            c.order_at(
                                comparator,
                                *elements.add(a as usize),
                                *elements.add(b as usize),
                            )
                        })
                    })
                },
            );
        },
    );
}

unsafe fn apply_sorted_indices(data: &RootedArrayElems<'_>, order: &mut [u32]) {
    // No user code or GC allocation below. Apply the permutation by cycles,
    // then rebuild the layout and remembered edges once, as in sort's dense
    // receiver write-back. This replaces O(n log n) barriered element writes
    // with O(n) writes, without suppressing any collection in the comparator.
    let arr = data.arr();
    let elements = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
    mark_array_layout_unknown(arr);
    // SATB: the permutation moves elements inside the cell; log the old words first.
    crate::gc::satb_log_range(elements as *const u64, order.len());
    for start in 0..order.len() {
        if order[start] as usize == start {
            continue;
        }
        let saved = *elements.add(start);
        let mut dest = start;
        loop {
            let source = order[dest] as usize;
            order[dest] = dest as u32;
            if source == start {
                // GC_STORE_AUDIT(BARRIERED): permutation stores are followed by the rebuild below, with no intervening safepoint.
                *elements.add(dest) = saved;
                break;
            }
            // GC_STORE_AUDIT(BARRIERED): same callback-free permutation region.
            *elements.add(dest) = *elements.add(source);
            dest = source;
        }
    }
    rebuild_array_layout(arr);
}

/// Default (no-comparator) SortCompare over a rooted buffer: ToString each
/// element (user `toString`/`valueOf` can run — and can sweep or move the
/// buffer), sort a rank permutation on the owned `String` keys (GC-inert,
/// total order — never panics), then apply the permutation. Element bits are
/// only ever read fresh from the rooted array after the last user code.
unsafe fn sort_default_rooted(vals: &RootedArrayElems<'_>, n: usize) {
    if n <= 1 {
        return;
    }
    let mut keys: Vec<String> = Vec::with_capacity(n);
    for i in 0..n {
        keys.push(sort_key_string(vals.get(i)));
    }
    let order = crate::cold_sort::stable_order(n, &mut |a, b| {
        crate::string::utf16_cmp_bytes(keys[a].as_bytes(), keys[b].as_bytes())
    });
    // No user code below — a plain snapshot Vec is safe for the permutation.
    let snapshot: Vec<f64> = (0..n).map(|i| vals.get(i)).collect();
    for (i, &src) in order.iter().enumerate() {
        vals.set(i, snapshot[src as usize]);
    }
}

/// Sort the first `count` element slots of `temp` (a dense collection array
/// with no holes / no undefined) per `SortCompare`: with the user comparator
/// when present, else the default ToString lexicographic order. `temp` is
/// rooted here for the duration — the caller's raw pointer may be STALE on
/// return whenever a comparator / ToString moved the array, so the current
/// header is returned; callers must either switch to it or hold their own
/// rooted handle. Used by the exotic spec path and the generic array-like
/// engine.
pub(crate) unsafe fn sort_rooted_values(
    temp: *mut ArrayHeader,
    count: usize,
    cmp: Option<ComparatorCall>,
) -> *mut ArrayHeader {
    if count <= 1 {
        return temp;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let data = RootedArrayElems::new(&scope, temp);
    match cmp {
        Some(c) => {
            let cmp_handle = scope.root_raw_const_ptr(c.comparator);
            with_sorted_indices(&data, count, &c, &cmp_handle, |order| {
                apply_sorted_indices(&data, order);
            });
        }
        None => sort_default_rooted(&data, count),
    }
    data.arr()
}

// ---------------------------------------------------------------------------
// Object.prototype indexed-property probe (sort-local).
//
// `array_spec_has_index` / `array_spec_get` consult own properties and
// `Array.prototype`, but an element can also be inherited from
// `Object.prototype` (`Object.prototype[2] = 4` — test262
// sort/precise-prototype-element). Probing per call keeps the hot iteration
// predicates in `indexing.rs` untouched; sort is the only caller that pays.
// ---------------------------------------------------------------------------

fn object_prototype_value() -> Option<f64> {
    let proto = crate::object::builtin_prototype_value("Object");
    let proto_v = crate::value::JSValue::from_bits(proto.to_bits());
    if proto_v.is_pointer() {
        Some(proto)
    } else {
        None
    }
}

/// Own array-index keys of `Object.prototype` (usually empty). Computed once
/// per sort call; the result gates the per-index inherited reads below.
fn object_prototype_numeric_keys() -> Vec<u32> {
    // The shared write/defineProperty latch is false until an indexed own
    // property can exist. Consult it before resolving the builtin Object:
    // doing that unconditionally bootstraps all global builtins on the first
    // sort, even when this program has never touched Object.prototype.
    if !crate::array::object_prototype_has_index_flag() {
        return Vec::new();
    }
    let Some(proto) = object_prototype_value() else {
        return Vec::new();
    };
    let names = crate::object::js_object_get_own_property_names(proto);
    let jv = crate::value::JSValue::from_bits(names.to_bits());
    if !jv.is_pointer() {
        return Vec::new();
    }
    let arr = jv.as_pointer::<ArrayHeader>();
    if arr.is_null() {
        return Vec::new();
    }
    let mut keys = Vec::new();
    unsafe {
        // Root the freshly-built names array: `sort_key_string` can allocate
        // (ToString of a non-string key), and a GC at that allocation point
        // would sweep — or move — the otherwise-unreferenced array while the
        // loop still reads its elements.
        let scope = crate::gc::RuntimeHandleScope::new();
        let names = RootedArrayElems::new(&scope, arr as *mut ArrayHeader);
        let len = (*names.arr()).length as usize;
        for i in 0..len {
            let s = sort_key_string(names.get(i));
            if !s.is_empty()
                && s.bytes().all(|b| b.is_ascii_digit())
                && let Ok(k) = s.parse::<u32>()
            {
                keys.push(k);
            }
        }
    }
    keys
}

pub(crate) fn object_prototype_index_get(index: u32) -> f64 {
    let receiver =
        object_prototype_value().unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED));
    object_prototype_index_get_with_receiver(index, receiver)
}

pub(crate) fn object_prototype_index_get_with_receiver(index: u32, receiver: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    // The intrinsic chain is independent of a reassigned global Object.
    // The existing address resolver also heals collector/growth forwarding.
    let addr = super::object_prototype_addr();
    if addr == 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let key = index.to_string();
    unsafe {
        crate::object::own_property_get_by_bytes(
            addr as *const crate::object::ObjectHeader,
            key.as_bytes(),
            receiver.get_nanbox_f64(),
        )
    }
    .map(|v| f64::from_bits(v.bits()))
    .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// `true` when `Object.prototype` carries an own `<index>` property (data or
/// accessor). Used by the sort spec path and the `in` operator's array arm.
pub(crate) fn object_prototype_has_index_prop(index: u32) -> bool {
    let Some(proto) = object_prototype_value() else {
        return false;
    };
    let addr = (proto.to_bits() & crate::value::POINTER_MASK) as usize;
    if crate::object::get_accessor_descriptor(addr, &index.to_string()).is_some() {
        return true;
    }
    let s = index.to_string();
    let key = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
    let key_v = f64::from_bits(crate::value::JSValue::string_ptr(key).bits());
    crate::object::js_object_has_own(proto, key_v).to_bits() == 0x7FFC_0000_0000_0004
}

/// Spec `Set(O, ToString(j), v, true)` for the sort write-back: when the
/// receiver has NO own property at `j` and `Object.prototype` carries an
/// accessor there, OrdinarySet walks the chain and invokes that SETTER with
/// the array as receiver (test262 sort/precise-prototype-accessors) — a plain
/// `js_array_set_f64_extend` would create an own data slot instead.
///
/// The receiver travels as a rooted handle (updated in place when
/// `js_array_set_f64_extend` reallocates it, or when a setter-triggered GC
/// moves it), and `value` is rooted for the duration: the prototype probe
/// above the write can allocate, and a moving minor at that point would
/// otherwise leave `value` holding a pre-move address.
unsafe fn sort_spec_set(
    arr_handle: &crate::gc::RuntimeHandle<'_>,
    index: u32,
    value: f64,
    objproto_keys: &[u32],
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value_handle = scope.root_nanbox_f64(value);
    if objproto_keys.contains(&index)
        && !arr_handle.with_const_ptr(|arr| crate::array::array_has_own_index(arr, index))
        && let Some(proto) = object_prototype_value()
    {
        let addr = (proto.to_bits() & crate::value::POINTER_MASK) as usize;
        if let Some(acc) = crate::object::get_accessor_descriptor(addr, &index.to_string()) {
            if acc.set != 0 {
                crate::object::invoke_accessor_setter(
                    acc.set,
                    crate::value::js_nanbox_pointer(
                        arr_handle.get_raw_mut_ptr::<ArrayHeader>() as i64
                    ),
                    value_handle.get_nanbox_f64(),
                );
            } else {
                arr_handle.with_mut_ptr::<ArrayHeader, _>(|array| {
                    crate::error::throw_getter_only(
                        crate::value::js_nanbox_pointer(array as i64),
                        &index.to_string(),
                    )
                });
            }
            return;
        }
    }
    let updated = js_array_set_f64_extend_strict(
        arr_handle.get_raw_mut_ptr::<ArrayHeader>(),
        index,
        value_handle.get_nanbox_f64(),
    );
    arr_handle.set_raw_mut_ptr(updated);
}

unsafe fn sort_spec_delete(receiver: &crate::gc::RuntimeHandle<'_>, index: u32) {
    let (deleted, _) = receiver.across_mut::<ArrayHeader, _>(|| {
        receiver.with_mut_ptr(|arr| crate::array::js_array_delete(arr, index))
    });
    if deleted == 0 {
        super::push_pop::throw_cannot_delete_array_index(index);
    }
}

/// Publish the private sorted snapshot. A comparator may have grown or
/// truncated the receiver, changed its descriptors, or modified its prototype.
/// Resolve forwarding and recheck the store protocol after the last callback.
unsafe fn publish_sorted_values(
    receiver: &crate::gc::RuntimeHandle<'_>,
    values: &RootedArrayElems<'_>,
    count: usize,
    undefined_count: usize,
    original_length: usize,
    order: Option<&[u32]>,
) -> *mut ArrayHeader {
    let arr = receiver.with_mut_ptr(clean_arr_ptr_mut);
    receiver.set_raw_mut_ptr(arr);
    let flags = array_object_flags_resolved(arr);
    if (*arr).length as usize >= original_length
        && (*arr).capacity as usize >= original_length
        && flags
            & (crate::gc::OBJ_FLAG_FROZEN
                | crate::gc::OBJ_FLAG_SEALED
                | crate::gc::OBJ_FLAG_NO_EXTEND)
            == 0
        && !super::indexing::array_iteration_is_exotic_resolved(arr)
    {
        // No user code or allocation in this region. Resolve each root once,
        // copy the dense prefix, and rebuild layout/barriers after all stores.
        let source =
            crate::array::array_elements_ptr(values.arr() as *const ArrayHeader) as *const f64;
        let dest = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
        mark_array_layout_unknown(arr);
        // SATB: the sorted copy overwrites the receiver's elements; log the old words first.
        crate::gc::satb_log_range(dest as *const u64, original_length);
        if let Some(order) = order {
            debug_assert_eq!(order.len(), count);
            for (i, &index) in order.iter().enumerate() {
                // GC_STORE_AUDIT(BARRIERED): the rebuild below covers these indexed stores, with no intervening safepoint.
                *dest.add(i) = *source.add(index as usize);
            }
        } else {
            // GC_STORE_AUDIT(BARRIERED): the bulk copy is covered by the rebuild below.
            std::ptr::copy_nonoverlapping(source, dest, count);
        }
        for i in count..count + undefined_count {
            // GC_STORE_AUDIT(POINTER_FREE): undefined has no child edge.
            *dest.add(i) = f64::from_bits(crate::value::TAG_UNDEFINED);
        }
        for i in count + undefined_count..original_length {
            // GC_STORE_AUDIT(POINTER_FREE): a deleted slot has no child edge.
            *dest.add(i) = f64::from_bits(crate::value::TAG_HOLE);
        }
        // EK §3.1 `sort`: the values and undefineds now fill the front and
        // the holes the rest of the original range.
        let prefix = (*arr).ek_prefix;
        crate::array::ek_set_prefix(arr, prefix, (count + undefined_count) as u32);
        crate::array::ek_debug_verify(arr);
        rebuild_array_layout(arr);
        return arr;
    }

    let prototype_keys = object_prototype_numeric_keys();
    for i in 0..count {
        sort_spec_set(
            receiver,
            i as u32,
            values.get(order.map_or(i, |indices| indices[i] as usize)),
            &prototype_keys,
        );
    }
    for i in count..count + undefined_count {
        sort_spec_set(
            receiver,
            i as u32,
            f64::from_bits(crate::value::TAG_UNDEFINED),
            &prototype_keys,
        );
    }
    for i in count + undefined_count..original_length {
        sort_spec_delete(receiver, i as u32);
    }
    receiver.get_raw_mut_ptr::<ArrayHeader>()
}

// ---------------------------------------------------------------------------
// Spec-ops sort path for a real-array receiver (ECMA-262 §23.1.3.30
// SortIndexedProperties with holes skipped): collect via [[HasProperty]] /
// [[Get]] (own accessors + Array.prototype + Object.prototype), sort the
// collected values (undefined trailing, never fed to the comparator), then
// write back via [[Set]] (firing setters) and [[Delete]] the trailing range.
// ---------------------------------------------------------------------------

unsafe fn array_sort_spec_path(
    arr: *mut ArrayHeader,
    cmp: Option<ComparatorCall>,
    objproto_keys: &[u32],
) -> *mut ArrayHeader {
    let len = (*arr).length;

    // Root the receiver BEFORE the temp allocation below (which can trigger
    // GC) and re-derive it after every spec op — [[HasProperty]]/[[Get]]/
    // [[Set]] fire user accessors that can allocate, sweeping or moving it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_mut_ptr(arr);
    let cmp_handle = cmp.map(|c| scope.root_raw_const_ptr(c.comparator));

    // Collect present elements into a GC-rooted temp array whose element
    // buffer keeps accessor-produced values alive — and CURRENT — across
    // comparator calls (a plain Rust Vec is invisible to the collector).
    let temp = RootedArrayElems::new(&scope, js_array_alloc_with_length(len));
    let mut count = 0usize;
    let mut undef_count = 0usize;
    for j in 0..len {
        let (present, value) =
            if crate::array::array_spec_has_index(arr_handle.get_raw_mut_ptr::<ArrayHeader>(), j) {
                (
                    true,
                    crate::array::array_spec_get(arr_handle.get_raw_mut_ptr::<ArrayHeader>(), j),
                )
            } else if objproto_keys.contains(&j) {
                (true, object_prototype_index_get(j))
            } else {
                (false, 0.0)
            };
        if present {
            if is_undefined_bits(value.to_bits()) {
                undef_count += 1;
            } else {
                temp.set(count, value);
                count += 1;
            }
        }
    }
    (*temp.arr()).length = count as u32;
    rebuild_array_layout(temp.arr());
    let item_count = count + undef_count;

    // Sort the defined values; the scratch buffer is a second rooted array.
    let cmp = cmp.map(|c| c.current(cmp_handle.as_ref().unwrap()));
    let _ = sort_rooted_values(temp.arr(), count, cmp);

    // Write back via [[Set]] (fires index setters / honors attrs), then
    // [[Delete]] the trailing [itemCount, len) range — restoring sparseness.
    // The receiver handle is updated in place by `sort_spec_set`, and the
    // sorted value is re-read from the rooted temp AFTER the previous
    // element's (possibly user-code-running) write.
    for j in 0..count {
        sort_spec_set(&arr_handle, j as u32, temp.get(j), objproto_keys);
    }
    for j in count..item_count {
        sort_spec_set(
            &arr_handle,
            j as u32,
            f64::from_bits(crate::value::TAG_UNDEFINED),
            objproto_keys,
        );
    }
    for j in item_count..len as usize {
        sort_spec_delete(&arr_handle, j as u32);
    }
    arr_handle.get_raw_mut_ptr::<ArrayHeader>()
}

/// Whether the dense raw-store sort would diverge from the spec protocol for
/// this receiver. Mirrors `array_iteration_is_exotic`, plus the
/// `Object.prototype` numeric-key pollution case that only matters when the
/// array actually has holes for an inherited element to show through.
unsafe fn sort_needs_spec_path(arr: *const ArrayHeader, objproto_keys: &[u32]) -> bool {
    // Frozen indexed properties must go through strict Set/Delete, even when
    // their storage is dense. Preserve the trivial-array early return: Node
    // does not attempt indexed writes when the receiver has fewer than two
    // elements. All-hole arrays still succeed via deletion of absent keys.
    if (*arr).length > 1 && crate::array::array_is_frozen(arr) {
        return true;
    }
    if crate::array::array_iteration_is_exotic(arr) {
        return true;
    }
    if objproto_keys.is_empty() {
        return false;
    }
    let length = (*arr).length as usize;
    let elements = crate::array::array_elements_ptr(arr) as *const f64;
    (0..length).any(|i| (*elements.add(i)).to_bits() == crate::value::TAG_HOLE)
}

/// Array.prototype.sort() default sort with no comparator. Per JS
/// semantics, elements are converted to strings and compared
/// lexicographically; undefined elements trail every defined value and holes
/// trail those (neither is ever compared). Sorts in place and returns the
/// same array pointer.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_sort_default(arr: *mut ArrayHeader) -> *mut ArrayHeader {
    unsafe {
        // Runtime plain-object receiver behind a statically-Array variable
        // (test262 sort/S15.4.4.11_A6_T2 #5) — run the generic engine.
        // Probe the RAW pointer BEFORE the array-plausibility clean (which
        // may NULL an object receiver out, silently no-op'ing the sort).
        if let Some(recv) = crate::array::non_array_object_receiver(arr) {
            let sorted = crate::array::object_sort(recv, std::ptr::null());
            return (sorted.to_bits() & crate::value::POINTER_MASK) as *mut ArrayHeader;
        }
        // Issue #654: route typed-array receivers (compiler statically typed
        // `arr` as `Float64Array | Int32Array | …` and emitted the ArraySort
        // lowering) through the typed-array sorter, so element bytes are read
        // by the right per-kind accessor instead of as raw f64 AND the default
        // comparison is the numeric one %TypedArray%.prototype.sort specifies
        // (§23.2.3.29), not `Array.prototype.sort`'s ToString order.
        //
        // #8096: asked BEFORE `clean_arr_ptr` for the reason
        // `typed_array_receiver` documents. Written after the clean this is
        // unreachable — since #7574 the funnel returns null for every tracked
        // non-`GC_TYPE_ARRAY` object, and every typed array is a tracked
        // `GC_TYPE_TYPED_ARRAY` one — so `ta.sort()` would sort nothing.
        if let Some(ta) = crate::array::typed_array_receiver(arr) {
            return crate::typedarray_hook_slots::js_typed_array_sort_default(ta)
                as *mut ArrayHeader;
        }
        let receiver = arr;
        let arr = clean_arr_ptr(arr as *const ArrayHeader) as *mut ArrayHeader;
        if arr.is_null() {
            return crate::array::buffer_receiver_dispatch(receiver, "sort", &[])
                .map_or(arr, crate::array::dispatch_result_as_array);
        }
        sort_array_receiver(arr, None)
    }
}

crate::cteval!(pure);
/// Validate a `sort` / `toSorted` comparator argument (#2796).
///
/// Per ECMA-262, the comparator must be either `undefined` or a callable
/// function; any other value throws `TypeError` *before* sorting begins.
/// Takes the raw NaN-boxed comparator value (NOT a pre-unboxed pointer) so
/// it can distinguish `undefined`/`null`/numbers/etc.
///
/// Returns the resolved `ClosureHeader*` (as `i64`) for the comparator path,
/// or `0` when the argument is `undefined` (use the default sort path).
#[unsafe(no_mangle)]
pub extern "C" fn js_validate_array_comparator(cmp_boxed: f64) -> i64 {
    use crate::value::JSValue;
    let jv = JSValue::from_bits(cmp_boxed.to_bits());
    // undefined -> default sort path.
    if jv.is_undefined() {
        return 0;
    }
    // Callable closure or callable Proxy -> comparator path. Use the shared
    // validator rather than probing CLOSURE_MAGIC directly: Proxy values are
    // small registry ids, not dereferenceable ClosureHeader pointers.
    if jv.is_reference() {
        let ptr = (jv.bits() & crate::value::POINTER_MASK) as *const ClosureHeader;
        if !crate::closure::get_valid_func_ptr(ptr).is_null() {
            return ptr as i64;
        }
        // #9681: DirectCall2 deliberately falls back to js_closure_call2 for
        // this bare proxy id, which then performs the Proxy [[Call]]. Check
        // callability here so a Proxy of a non-callable still throws before
        // sorting starts.
        if crate::proxy_hooks::proxy_is_proxy(cmp_boxed) == 1
            && crate::proxy_hooks::proxy_wraps_callable(cmp_boxed)
        {
            return ptr as i64;
        }
    }
    // Anything else (null, number, string, object, boolean) is a TypeError.
    throw_invalid_comparator(cmp_boxed);
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_VALIDATE_ARRAY_COMPARATOR: extern "C" fn(f64) -> i64 = js_validate_array_comparator;

#[cold]
fn throw_invalid_comparator(cmp_boxed: f64) -> ! {
    // Stringify the supplied value the way Node renders it in the message,
    // e.g. "null", "1". `js_jsvalue_to_string` yields the JS String form.
    let value_str = {
        let sp = crate::value::js_jsvalue_to_string(cmp_boxed);
        if sp.is_null() {
            String::new()
        } else {
            unsafe {
                let header = &*(sp as *const crate::string::StringHeader);
                let bytes_ptr =
                    (sp as *const u8).add(std::mem::size_of::<crate::string::StringHeader>());
                let slice = std::slice::from_raw_parts(bytes_ptr, header.byte_len as usize);
                std::str::from_utf8(slice).unwrap_or("").to_string()
            }
        }
    };
    // V8's diagnostic renderer uses #<Object> for an ordinary object (and a
    // transparent Proxy of one), while JavaScript ToString yields
    // [object Object]. Keep the existing ToString spellings for arrays,
    // symbols, primitives, and other object kinds.
    let value_str = if value_str == "[object Object]" {
        "#<Object>".to_string()
    } else {
        value_str
    };
    let message = format!(
        "The comparison function must be either a function or undefined: {}",
        value_str
    );
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg));
}

/// sort - sort array in-place using a comparator closure
/// The comparator takes (a, b) and returns negative if a < b, positive if a > b, 0 if equal
/// Returns the same array pointer (sorts in-place)
#[unsafe(no_mangle)]
pub extern "C" fn js_array_sort_with_comparator(
    arr: *mut ArrayHeader,
    comparator: *const ClosureHeader,
) -> *mut ArrayHeader {
    sort_with_comparator(arr, comparator, ArraySortMethod::Sort)
}

/// `toSorted`'s sort of its fresh copy: the steps of `sort` except for the
/// order of comparator calls on short arrays (see [`ArraySortMethod`]).
pub(crate) fn sort_copy_with_comparator(
    arr: *mut ArrayHeader,
    comparator: *const ClosureHeader,
) -> *mut ArrayHeader {
    sort_with_comparator(arr, comparator, ArraySortMethod::ToSorted)
}

fn sort_with_comparator(
    arr: *mut ArrayHeader,
    comparator: *const ClosureHeader,
    method: ArraySortMethod,
) -> *mut ArrayHeader {
    // #2796: a null comparator (validated `undefined`, or absent) means
    // "use the default sort path".
    if comparator.is_null() {
        return js_array_sort_default(arr);
    }
    // #11419: the callback runs with `this` undefined (a plain call), not
    // the receiver of whatever method dispatch encloses this call.
    unsafe {
        // Runtime plain-object receiver behind a statically-Array variable —
        // probe the RAW pointer before the array-plausibility clean.
        if let Some(recv) = crate::array::non_array_object_receiver(arr) {
            let sorted = crate::array::object_sort(recv, comparator);
            return (sorted.to_bits() & crate::value::POINTER_MASK) as *mut ArrayHeader;
        }
        // Issue #654 / #8096: same routing as `js_array_sort_default`, and
        // asked at the same point — before `clean_arr_ptr` rejects the
        // receiver — for the same reason.
        if let Some(ta) = crate::array::typed_array_receiver(arr) {
            return crate::typedarray_hook_slots::js_typed_array_sort_with_comparator(ta, comparator)
                as *mut ArrayHeader;
        }
        let receiver = arr;
        let arr = clean_arr_ptr(arr as *const ArrayHeader) as *mut ArrayHeader;
        if arr.is_null() {
            let args = [crate::array::callback_arg(comparator)];
            return crate::array::buffer_receiver_dispatch(receiver, "sort", &args)
                .map_or(arr, crate::array::dispatch_result_as_array);
        }
        sort_array_receiver(
            arr,
            Some(ComparatorCall {
                method,
                ..ComparatorCall::new(comparator)
            }),
        )
    }
}

/// Shared real-array sort body: route exotic receivers to the spec-ops path,
/// dense receivers to the in-place fast paths (with the hole/undefined
/// partition applied for BOTH the default and comparator sorts).
unsafe fn sort_array_receiver(
    arr: *mut ArrayHeader,
    cmp: Option<ComparatorCall>,
) -> *mut ArrayHeader {
    // Root the receiver up front: every branch below can run user code
    // (comparator, ToString, prototype accessors) or allocate before touching
    // it again, and a bare Rust local is invisible to the collector.
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_mut_ptr(arr);
    let cmp_handle = cmp.map(|c| scope.root_raw_const_ptr(c.comparator));
    let objproto_keys = object_prototype_numeric_keys();
    let arr = arr_handle.get_raw_mut_ptr::<ArrayHeader>();
    if sort_needs_spec_path(arr, &objproto_keys) {
        let cmp = cmp.map(|c| c.current(cmp_handle.as_ref().unwrap()));
        return array_sort_spec_path(arr, cmp, &objproto_keys);
    }

    let length = (*arr).length as usize;
    if length <= 1 {
        return arr;
    }
    let elements_ptr = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;

    // ECMAScript SortIndexedProperties + CompareArrayElements: array holes
    // are excluded from the sort and trail every element, and `undefined`
    // elements sort to the very end (after all defined values) WITHOUT the
    // comparator / ToString ever running for them. Detect their presence up
    // front; a dense, all-defined array keeps the fast in-place path.
    // An object among the elements: its conversion to a string can change the
    // receiver, so the default sort works on a copy too.
    let mut has_special = false;
    let mut has_object = false;
    for i in 0..length {
        let bits = (*elements_ptr.add(i)).to_bits();
        if bits == crate::value::TAG_HOLE || is_undefined_bits(bits) {
            has_special = true;
            break;
        }
        has_object |= crate::value::is_reference_bits(bits);
    }
    if has_special {
        // Gather defined (non-hole, non-undefined) elements into a rooted
        // collection array; tally the undefined and hole counts to re-emit as
        // a trailing suffix. (A Rust Vec held the defined values before — a
        // moving minor during a comparator / ToString call rewrote the array
        // storage but left pre-move addresses in the Vec's copies.)
        let temp = RootedArrayElems::new(&scope, js_array_alloc_with_length(length as u32));
        let mut count = 0usize;
        let mut undef_count = 0usize;
        let mut hole_count = 0usize;
        {
            // Re-derive after the temp allocation above (which can GC).
            let arr = arr_handle.get_raw_mut_ptr::<ArrayHeader>();
            let elements_ptr =
                crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
            for i in 0..length {
                let v = *elements_ptr.add(i);
                let bits = v.to_bits();
                if bits == crate::value::TAG_HOLE {
                    hole_count += 1;
                } else if is_undefined_bits(bits) {
                    undef_count += 1;
                } else {
                    temp.set(count, v);
                    count += 1;
                }
            }
        }
        (*temp.arr()).length = count as u32;
        rebuild_array_layout(temp.arr());
        let cmp = cmp.map(|c| c.current(cmp_handle.as_ref().unwrap()));
        let _ = sort_rooted_values(temp.arr(), count, cmp);
        debug_assert_eq!(count + undef_count + hole_count, length);
        return publish_sorted_values(&arr_handle, &temp, count, undef_count, length, None);
    }

    let copied = || {
        let temp = RootedArrayElems::new(&scope, js_array_alloc_with_length(length as u32));
        // Re-derive after the temp allocation above (which can GC).
        let arr = arr_handle.get_raw_mut_ptr::<ArrayHeader>();
        let recv_elems = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *const f64;
        let dest = crate::array::array_elements_ptr(temp.arr() as *const ArrayHeader) as *mut f64;
        // GC_STORE_AUDIT(BARRIERED): initializing the private snapshot has no
        // safepoint before the layout/remembered-edge rebuild immediately below.
        std::ptr::copy_nonoverlapping(recv_elems, dest, length);
        rebuild_array_layout(temp.arr());
        temp
    };
    if cmp.is_none() && has_object {
        let temp = copied();
        sort_default_rooted(&temp, length);
        return publish_sorted_values(&arr_handle, &temp, length, 0, length, None);
    }
    let Some(c) = cmp else {
        // Dense default sort of primitives, in place: rank-permutation on
        // owned string keys over the rooted receiver.
        let vals = RootedArrayElems::new(&scope, arr);
        sort_default_rooted(&vals, length);
        return vals.arr();
    };

    // #6076: sort a GC-rooted COPY of the elements and publish it back only
    // after the comparator sort SUCCEEDS. A throwing comparator therefore
    // leaves the receiver's elements intact (an in-place sort corrupts them).
    // The copy stays rooted and unchanged throughout the comparator phase.
    // The merge engine moves only indices; every comparison reads the source
    // through its current handle after any prior callback moved its values.
    let cmp_handle = cmp_handle.unwrap();
    let temp = copied();
    // Consume the permutation directly while its workspace is still rooted.
    // The source stays immutable; this avoids permuting/rebuilding it only
    // to copy it into the receiver. Exotic write-back may call setters and
    // move values, so it continues to read the source through current roots.
    with_sorted_indices(&temp, length, &c, &cmp_handle, |order| {
        publish_sorted_values(&arr_handle, &temp, length, 0, length, Some(order))
    })
}
