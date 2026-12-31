//! "Could this receiver own a property that shadows the builtin?" (#10943)
//!
//! # The bug this answers
//!
//! ECMA-262 resolves `recv.m(a)` as `Get(recv, "m")` then `Call`, so an own
//! `m` beats a builtin. perry lowers a method call to a DIRECT native call
//! (`js_map_get`, `js_date_*`, `js_array_*`, …) whenever it can prove the
//! receiver's KIND — and an own property that shadows the method leaves that
//! proof completely intact: `const m = new Map(); m.get = () => 1` is still
//! provably a Map. The result was a silent, PLAUSIBLE wrong value: a
//! zero-argument `Map.prototype.get` returns `undefined`, `RegExp.test` a
//! boolean, `Date.getTime` a number. Nothing throws.
//!
//! #10476 fixed the same bug for UNPROVEN receivers — their runtime kind
//! picks the builtin or the universal dispatcher, "which finds an own or
//! inherited user method". **A proof of KIND was being treated as a proof of
//! NO OWN OVERRIDE.** This module supplies the missing half of the condition.
//!
//! # Shape of the answer
//!
//! [`js_receiver_may_own_named_method`] is the condition of a diamond the
//! caller emits: false takes the direct builtin call, true takes the
//! universal method dispatcher. It only ever CHOOSES A BRANCH. It does not
//! resolve the property and call it — an own slot can hold a builtin thunk
//! that dispatches by name again, and an earlier attempt at this fix did
//! exactly that and overflowed the stack on
//! `test_bound_timer_dispatch_roots_args_during_async_hook_init_gc`. A
//! fail-closed answer may decline a fast path; it may not substitute an
//! action of its own.
//!
//! # Why a global flag rather than a per-cell bit
//!
//! `GcHeader::_reserved` has **no free bits** (`gc/types.rs`'s bit map says so
//! outright, and bits 12/13 are actively ERASED by `set_layout_state` —
//! #8690 and #10842 both lost a flag there). Arrays already carry
//! `GC_ARRAY_KEY_ATTRS`, but Map/Set/Date/RegExp keep their own named
//! properties in a per-thread side table, so there is no per-cell bit to read
//! and their `ObjectMeta` is usually null — asking there would mean
//! MATERIALISING a record to read an almost-always-clear flag.
//!
//! So the first question is process-global: *has any non-`ObjectHeader` cell
//! anywhere ever taken a named property?* Overwhelmingly the answer is no and
//! the cost is one relaxed load. This is the `accessors_in_use` idiom the read
//! path already uses.
//!
//! The flag is **set-only and over-approximating**, both deliberately. Set-only
//! because clearing it on delete would reopen the hole for
//! delete-then-shadow, exactly as `GC_ARRAY_KEY_ATTRS` is monotonic. Over-
//! approximating because it is armed at the TOP of the exotic-store gauntlet,
//! before that gauntlet's per-kind branches (buffer table, stream table, the
//! meta/expando paths): there is no single install funnel, and a missed
//! installer is the same silent wrong value this module exists to remove.
//! Arming early covers every kind, including ones added later, and the only
//! cost of a spurious arm is that the diamond's slow side runs.

use std::sync::atomic::Ordering;

crate::cteval!(pure);
/// Has any non-`ObjectHeader` cell ever taken a named property that could
/// shadow a builtin on a guarded receiver?
///
/// Set-only. See the module docs for why it is armed early and never cleared.
/// Exported so EMITTED CODE can test it inline. The guard's common case is
/// "nothing anywhere has ever installed a named property on a non-ordinary
/// cell", and paying a call to learn that cost +38 instructions on every
/// proven-Map builtin call. This is the same shape as
/// `PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT`: a counter-shaped gate the
/// emitted guard reads with one monotonic load and a not-taken branch, with
/// the call left behind it for the case that is almost never taken.
///
/// The runtime's own builtin definitions do not arm it unless their owner is
/// a Map, Set or Date cell (#10697; see [`as_builtin_definition`]). [`OWN_NAMED_PROP_EVER`]
/// is armed by every install, builtin or not, for the dispatcher.
///
/// A `u32` rather than a bool so the emitted load matches the barrier gate's
/// alignment and width; only zero / non-zero is meaningful.
///
/// #11915: also armed when a builtin prototype is modified
/// ([`note_builtin_proto_modified`]); the predicate then answers "may own"
/// for a receiver whose prototype is not pristine, which is how the guards
/// this flag gates prove `Pristine` without a test of their own.
#[unsafe(no_mangle)]
pub static PERRY_OWN_NAMED_PROP_INSTALLED: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0);

/// Arm [`PERRY_OWN_NAMED_PROP_INSTALLED`] because a builtin prototype was
/// modified (#11915, `builtin_proto`): from now on the emitted guard asks
/// [`js_receiver_may_own_named_method`], which answers from
/// `builtin_proto::receiver_pristine`.
#[inline]
pub(crate) fn note_builtin_proto_modified() {
    if PERRY_OWN_NAMED_PROP_INSTALLED.load(Ordering::Relaxed) == 0 {
        PERRY_OWN_NAMED_PROP_INSTALLED.store(1, Ordering::Relaxed);
    }
}

/// May some cell that is no array hold a named property
/// ([`PERRY_OWN_NAMED_PROP_INSTALLED`])?
#[inline(always)]
pub(crate) fn cells_may_hold_names() -> bool {
    PERRY_OWN_NAMED_PROP_INSTALLED.load(Ordering::Relaxed) != 0
}

/// Has any non-`ObjectHeader` cell ever taken a named property at all,
/// including the runtime's own builtin definitions? Set-only, like
/// [`PERRY_OWN_NAMED_PROP_INSTALLED`] (#10697).
static OWN_NAMED_PROP_EVER: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

crate::perry_thread_local! {
    /// Set while the runtime runs its own builtin definitions (#10697). A
    /// flag, never an address.
    static BUILTIN_INTRINSIC_INSTALL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
crate::perry_thread_local! {
    /// Test-only: installs on this thread that armed the guard's flag. The
    /// flag itself is process-global and set-only, so another test has
    /// usually armed it already and it cannot be observed changing (#10697).
    pub(crate) static ARMS_NOTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Run `install`, one of the runtime's own builtin definitions, so that the
/// named-property installs it makes arm [`PERRY_OWN_NAMED_PROP_INSTALLED`]
/// only when their owner is a Map, Set or Date cell (#10697).
///
/// Populating `globalThis` installs statics on constructor intrinsics such as
/// `%TypedArray%` (closure cells), `constructor` on `Array.prototype` (an
/// array cell), and aliases such as `Number.parseFloat`. Each of those stores
/// passes the exotic gauntlet that arms the flag. One lazy population anywhere
/// in a program then sent every guarded `Map`/`Set`/`Date` builtin call
/// through the authoritative `hasOwn` predicate: about 600 instructions on
/// each `m.get(k)`, 4.2x node in #10697's count-by-category shape.
///
/// The flag answers for the emitted guard and its predicate only, and those
/// protect proven Map, Set, Array and Date receivers. An array answers from
/// its own header and named-property storage, never from this flag, and a
/// declared-`Map` receiver of any other kind is brand-checked into generic
/// dispatch. So only an install onto a Map, Set or Date cell can matter to
/// it, and [`note_exotic_named_prop_install`] still arms for those, and for an
/// owner whose header cannot be read, inside this scope too. A builtin
/// definition installs the builtin itself in any case, never a user override
/// of it. [`OWN_NAMED_PROP_EVER`] is armed exactly as before.
///
/// Thread-local rather than save-and-restore of the global flag, so an arm by
/// another thread in the same window is never undone. Nests.
/// Is this thread inside [`as_builtin_definition`]? The builtin-prototype
/// fact (`builtin_proto::note_write`) does not count the runtime's own
/// definitions as modifications.
pub(crate) fn in_builtin_definition() -> bool {
    BUILTIN_INTRINSIC_INSTALL.with(|flag| flag.get())
}

pub(crate) fn as_builtin_definition<R>(install: impl FnOnce() -> R) -> R {
    let outer = BUILTIN_INTRINSIC_INSTALL.with(|flag| flag.replace(true));
    // Restored on unwind too: a leaked `true` would stop user installs from
    // arming, which is the silent wrong value the flag exists to prevent.
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            BUILTIN_INTRINSIC_INSTALL.with(|flag| flag.set(self.0));
        }
    }
    let _restore = Restore(outer);
    install()
}

/// Can a named property on `owner` shadow a builtin that the emitted guard
/// answers from [`PERRY_OWN_NAMED_PROP_INSTALLED`]? `owner` is an address or
/// NaN-boxed pointer bits. Unreadable owners answer yes.
fn owner_is_flag_guarded(owner: usize) -> bool {
    let bits = owner as u64;
    let addr = if bits >> 48 == 0x7FFD {
        (bits & crate::value::POINTER_MASK) as usize
    } else {
        owner
    };
    // SAFETY: `try_read_gc_header` validates the address before reading.
    match unsafe { crate::value::addr_class::try_read_gc_header(addr) } {
        Some(header) => matches!(
            header.obj_type,
            crate::gc::GC_TYPE_MAP | crate::gc::GC_TYPE_SET | crate::gc::GC_TYPE_DATE_CELL
        ),
        None => true,
    }
}

/// Armed where a non-ordinary `owner` takes a named property: the top of
/// `field_set_by_name`'s exotic-store gauntlet and the exotic expando store.
#[inline]
pub(crate) fn note_exotic_named_prop_install(owner: usize) {
    if !OWN_NAMED_PROP_EVER.load(Ordering::Relaxed) {
        OWN_NAMED_PROP_EVER.store(true, Ordering::Relaxed);
    }
    if BUILTIN_INTRINSIC_INSTALL.with(std::cell::Cell::get) && !owner_is_flag_guarded(owner) {
        return;
    }
    #[cfg(test)]
    ARMS_NOTED.with(|n| n.set(n.get() + 1));
    // Relaxed is enough: a stale `false` can only be read by a thread that has
    // not yet observed the store, and that thread's own receivers cannot be
    // the one just written (the write happens-before any publication of the
    // receiver to another thread — perry workers deep-copy rather than share
    // `ObjectHeader`s, #6185).
    if PERRY_OWN_NAMED_PROP_INSTALLED.load(Ordering::Relaxed) == 0 {
        PERRY_OWN_NAMED_PROP_INSTALLED.store(1, Ordering::Relaxed);
    }
}

crate::cteval!(pure);
/// May `recv` own a property named `name` that must beat a builtin?
///
/// `1` = maybe (take the universal dispatcher), `0` = provably not (take the
/// direct builtin call). **Never answers `0` for anything it cannot prove**,
/// which is the whole contract: a wrong `0` is a silent wrong value, a wrong
/// `1` is only slower.
///
/// # Safety
/// `recv` is any NaN-boxed value; `key` is a live NaN-boxed interned string
/// from the codegen string pool.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_receiver_may_own_named_method(recv: f64, key: f64) -> i32 {
    // #11915: a receiver whose builtin prototype was modified (or an array
    // with its own `[[Prototype]]`) does not read the builtin either. The
    // emitted guard's gate (`PERRY_OWN_NAMED_PROP_INSTALLED`) is armed by
    // every such modification, so this answer is how a proven Map, Set or
    // Date site — and every receiver kind the gate guards — proves
    // `Pristine` with no test of its own.
    if !super::builtin_proto::receiver_pristine(recv) {
        return 1;
    }
    let jsval = crate::JSValue::from_bits(recv.to_bits());
    if !jsval.is_pointer() {
        // A primitive's methods come from its wrapper prototype; it has no own
        // properties of its own.
        return 0;
    }
    let addr = (recv.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
    if addr == 0 {
        return 0;
    }

    if let Some(header) = crate::value::addr_class::try_read_gc_header(addr) {
        if crate::gc_type_is_array!(header.obj_type) {
            // Every own named property of an array (data or accessor, string
            // or symbol key) lives in its named layout object (§6a), so the
            // array owns `key` exactly when that object does.
            let live = crate::array::clean_arr_ptr(addr as *const crate::array::ArrayHeader);
            if live.is_null()
                || crate::array::array_object_flags_resolved(live)
                    & crate::gc::GC_ARRAY_CUSTOM_PROTO
                    != 0
            {
                return authoritative_has_own(recv, key);
            }
            let named = crate::array::array_property_bag_resolved(live);
            if named.is_null() {
                return 0;
            }
            return authoritative_has_own(crate::value::js_nanbox_pointer(named as i64), key);
        }
        if header.obj_type == crate::gc::GC_TYPE_LAZY_ARRAY {
            return authoritative_has_own(recv, key);
        }
    } else {
        // No readable GC header. Cannot prove absence — decline.
        return 1;
    }

    if PERRY_OWN_NAMED_PROP_INSTALLED.load(Ordering::Relaxed) == 0 {
        // Nothing anywhere in this process has ever put a named property on a
        // non-object cell, so this receiver cannot have one. The common case,
        // and the reason this is cheap.
        return 0;
    }

    authoritative_has_own(recv, key)
}

/// Is `recv` a live ordinary object (`GC_TYPE_OBJECT`: an object literal, a
/// class instance, an array-like) that is no Array subclass instance?
///
/// An Array method site is folded from the receiver's DECLARED type, and a
/// declared type is a hint: `const a: number[] = obj as any`, a JSON value, a
/// class instance behind an interface. Such a receiver reads no method from
/// `%Array.prototype%` unless its own chain says so, and nothing recorded on
/// the cell proves which method `Get(recv, name)` selects (it may be an own
/// property, an inherited one, an accessor, or absent: the call's TypeError),
/// so the site performs the real `Get`. An Array subclass instance keeps the
/// by-name builtin: its body resolves a class override itself
/// (`array::subclass`), as before.
///
/// # Safety
/// `recv` is any NaN-boxed value.
pub(crate) unsafe fn array_site_object_receiver(recv: f64) -> bool {
    let bits = recv.to_bits();
    let Some(header) = crate::value::addr_class::pointer_value_header(bits) else {
        return false;
    };
    // A typed array or buffer has no GC header (its registries answer): it
    // has methods of its own (`%TypedArray%.prototype.at`, ...).
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    if crate::buffer::is_registered_buffer(raw)
        || crate::typedarray_hook_slots::lookup_typed_array_kind(raw).is_some()
    {
        return true;
    }
    if crate::gc_type_is_array!(header.obj_type)
        || header.obj_type == crate::gc::GC_TYPE_LAZY_ARRAY
        || header.obj_type == crate::gc::GC_TYPE_PROXY
    {
        return false;
    }
    if crate::gc_type_is_object!(header.obj_type) {
        return header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
            && !crate::array::is_array_subclass_instance(recv);
    }
    // Any other cell (a Map, a Set, a Date, a closure, a Symbol, ...) reads
    // its methods from its own prototype: `Get` decides.
    true
}

/// A primitive behind an Array annotation: only the real `Get` answers for
/// it. `null` / `undefined` (the call's TypeError), a boolean, a Number, a
/// String (heap or inline: `String.prototype` has its own `at`, `indexOf`,
/// `slice`, `concat`, ...), a BigInt. None of them is an address: handed to a
/// builtin as one, a short string's payload is its BYTES, read as an Array
/// header (SIGSEGV), and a Number ran the builtin on an empty array-like
/// where node throws `x.push is not a function`. Only an object pointer
/// (`POINTER_TAG`, including the runtime-id band: a Proxy, a stream handle)
/// and a JS handle (`JS_HANDLE_TAG`) keep the receiver's own answer.
#[inline]
pub(crate) fn array_site_nullish_receiver(recv: f64) -> bool {
    // POINTER_TAG 0x7FFD, JS_HANDLE_TAG 0x7FFB.
    !matches!(recv.to_bits() >> 48, 0x7FFD | 0x7FFB)
}

crate::cteval!(pure);
/// THE predicate of every Array method site: must `recv.<key>(..)` perform
/// the real `Get` (`1`), or does `recv` resolve `key` to the realm's
/// `Array.prototype` builtin (`0`)?
///
/// [`js_receiver_may_own_named_method`] answers for the receiver kinds whose
/// builtins are lowered directly (an Array from its header and named layout,
/// a modified prototype, a Proxy); this adds the receivers the annotation lied
/// about ([`array_site_object_receiver`], [`array_site_nullish_receiver`]). The emitted guard of an Array site
/// asks this (`PERRY_ARRAY_METHOD_TIERS`, default), and the checked entries
/// (`builtin_proto_entries::array_admits`) apply the same two tests.
///
/// # Safety
/// As [`js_receiver_may_own_named_method`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_array_method_needs_get(recv: f64, key: f64) -> i32 {
    if array_site_nullish_receiver(recv) || array_site_object_receiver(recv) {
        return 1;
    }
    js_receiver_may_own_named_method(recv, key)
}

/// Check mode's test of a method-site verdict (codegen `method_site`): is
/// `recv` an Array exotic object that holds no own property `key` and has
/// no `[[Prototype]]` of its own, so that `recv.<key>` reads
/// `%Array.prototype%`'s member? (That member is the realm's: the runtime
/// refuses every write of a built-in method, DEC 250.) Unlike the guard's
/// predicate it does not read the prototype's shadow byte, which a refused
/// or unrelated write also sets.
///
/// # Safety
/// As [`js_receiver_may_own_named_method`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_array_member_witness(recv: f64, key: f64) -> i32 {
    let Some(header) = crate::value::addr_class::pointer_value_header(recv.to_bits()) else {
        return 0;
    };
    if !(crate::gc_type_is_array!(header.obj_type)
        || header.obj_type == crate::gc::GC_TYPE_LAZY_ARRAY)
        || header._reserved & crate::gc::GC_ARRAY_CUSTOM_PROTO != 0
    {
        return 0;
    }
    i32::from(authoritative_has_own(recv, key) == 0)
}

/// Check mode: is `recv` a typed array whose `key`, read off its real
/// prototype chain, is the runtime's built-in method of that name? The kind
/// alone does not say so: a write, a delete or a relink anywhere on the chain
/// changes the member. An accessor answers no without running.
///
/// # Safety
/// As [`js_receiver_may_own_named_method`].
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_typed_array_member_witness(recv: f64, key: f64) -> i32 {
    if crate::object::js_util_types_is_typed_array(recv).to_bits() != crate::value::TAG_TRUE {
        return 0;
    }
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let Some((ptr, len)) = crate::string::str_bytes_from_jsvalue(key, &mut scratch) else {
        return 0;
    };
    let name = std::slice::from_raw_parts(ptr, len as usize).to_vec();
    if super::method_call::lookup_is_observable(recv, &name) {
        return 0;
    }
    let method = super::method_call::spec_get_value(recv, &name);
    if !super::builtin_proto::is_builtin_method(method) {
        return 0;
    }
    let closure = (method.to_bits() & crate::value::POINTER_MASK) as usize;
    let own_name = crate::closure::closure_get_dynamic_prop(closure, "name");
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    i32::from(
        crate::string::str_bytes_from_jsvalue(own_name, &mut scratch)
            .is_some_and(|(ptr, len)| std::slice::from_raw_parts(ptr, len as usize) == name),
    )
}

/// `Object.hasOwn`'s own predicate — the one reflection uses, which answers
/// correctly for every cell kind and needs no readable ShapeId.
///
/// # Safety
/// `recv` is any NaN-boxed value; `key` is a live NaN-boxed interned string.
unsafe fn authoritative_has_own(recv: f64, key: f64) -> i32 {
    if !crate::JSValue::from_bits(key.to_bits()).is_string() {
        return 1;
    }
    let has_own = crate::object::object_ops::has_own::js_object_has_own(recv, key);
    i32::from(has_own.to_bits() == crate::value::TAG_TRUE)
}

/// This call's method name as a property key: the thread's canonical interned
/// header (#10957's runtime half), not a fresh `js_string_from_bytes` string (an arena
/// allocation and a copy on every dispatched call that reaches the own-override check, and
/// again for the `Get` that follows). The interned header is allocated once
/// per thread per name while the weak intern entry remains valid.
///
/// # Safety
/// `name_ptr`/`name_len` describe live UTF-8 bytes.
#[inline]
unsafe fn method_key(name_ptr: *const u8, name_len: usize) -> *mut crate::StringHeader {
    crate::string::canonical_key(std::slice::from_raw_parts(name_ptr, name_len))
}

/// [`authoritative_has_own`] for a key already in hand.
///
/// # Safety
/// `recv` is any NaN-boxed value; `key` is a live, non-null string header.
unsafe fn authoritative_has_own_key(recv: f64, key: *mut crate::StringHeader) -> i32 {
    authoritative_has_own(recv, f64::from_bits(crate::JSValue::string_ptr(key).bits()))
}

/// The receiver's own USER method of this name, if it has one.
///
/// `None` means "run the builtin": either nothing owns the name, or what owns
/// it is a BORROWED builtin (`m.get = Map.prototype.get`), which must take the
/// native arm — dispatching it by name again is how an earlier attempt at
/// #10943 recursed until the stack ran out. `array::generic`'s
/// `object_owns_user_method` identifies that borrowed case. An own
/// non-callable value must instead throw before the kind dispatcher runs.
///
/// # Safety
/// `recv` is any NaN-boxed value; `name` is this call's method name and
/// `callee_text` the callee its site wrote, which a not-callable throw prints.
pub(crate) unsafe fn own_user_method_value(
    recv: f64,
    name: &str,
    callee_text: Option<&str>,
) -> Option<f64> {
    // Nothing anywhere has ever put a named property on a non-object cell, so
    // nothing can shadow. The flag the runtime's own builtin installs also arm
    // (#10697), so this reads exactly as it did before they stopped arming the
    // emitted guard's.
    if !OWN_NAMED_PROP_EVER.load(Ordering::Relaxed) {
        return None;
    }
    resolve_own_user_method(recv, name, callee_text)
}

/// [`own_user_method_value`] without the global install arm, for a caller that
/// has already proven the receiver owns `name` by other means.
///
/// The array push arm is that caller (#11021): an array records its own named
/// properties in its header and its own side tables, and not every install
/// path passes the exotic-store gauntlet that arms
/// [`PERRY_OWN_NAMED_PROP_INSTALLED`] — `js_array_set_string_key` reaches
/// `array_named_property_set` directly. Consulting the global arm there would
/// be the flags-cannot-describe-the-receiver bug again, one layer down.
///
/// # Safety
/// As [`own_user_method_value`].
unsafe fn resolve_own_user_method(recv: f64, name: &str, callee_text: Option<&str>) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(recv);
    let jsval = crate::JSValue::from_bits(recv.get_nanbox_u64());
    if !jsval.is_pointer() {
        return None;
    }

    // Exotic cells keep their own named properties in the expando table.
    // Other cells need an own-presence check before the general getter: that
    // getter sees Array's own methods but would otherwise walk the prototype
    // and mistake an inherited builtin for an own value.
    let value =
        match crate::object::exotic_expando::exotic_expando_kind_of_value(recv.get_nanbox_f64()) {
            Some((addr, kind)) => f64::from_bits(crate::object::exotic_expando::value_lookup(
                kind, addr, name,
            )?),
            None => {
                // Mint (or find) the key BEFORE reading the receiver out of its
                // root: a first-use intern allocates, and the receiver passed
                // below must be the post-collection address.
                let key = method_key(name.as_ptr(), name.len());
                if key.is_null() {
                    return None;
                }
                let key =
                    scope.root_nanbox_f64(f64::from_bits(crate::JSValue::string_ptr(key).bits()));
                let key_ptr = || {
                    (key.get_nanbox_u64() & crate::value::POINTER_MASK) as *mut crate::StringHeader
                };
                if authoritative_has_own_key(recv.get_nanbox_f64(), key_ptr()) == 0 {
                    return None;
                }
                let raw = (recv.get_nanbox_u64() & crate::value::POINTER_MASK)
                    as *const crate::object::ObjectHeader;
                crate::object::js_object_get_field_by_name_f64(raw, key_ptr())
            }
        };
    // The borrowed-builtin classifier below allocates its key. Keep a callable
    // own value rooted until it returns, then hand the refreshed value to the
    // caller (which roots it before invoking it).
    let value = scope.root_nanbox_f64(value);
    if !crate::object::value_is_callable(value.get_nanbox_f64())
        && !crate::proxy_hooks::proxy_wraps_callable(value.get_nanbox_f64())
    {
        let shown = callee_text.unwrap_or(name);
        crate::error::js_throw_type_error_not_a_function(
            std::ptr::null(),
            0,
            shown.as_ptr(),
            shown.len(),
        );
    }
    // A borrowed builtin (`m.get = Map.prototype.get`) must keep the native
    // arm: dispatching it by name again is the recursion an earlier attempt
    // hit. The classifier `object_owns_user_method` uses is applied to the
    // value already read, rather than through that function, because it
    // performs the `Get` a second time — and an own ACCESSOR's getter is user
    // code that `Get(O, P)` runs exactly once.
    if !crate::array::value_is_own_user_method(value.get_nanbox_f64(), name) {
        return None;
    }
    Some(value.get_nanbox_f64())
}

/// Call an own USER method in Get-then-Call order, or `None` when the receiver
/// has no own user method of that name (nothing owns it, or what owns it is a
/// borrowed builtin, which must take the native arm).
///
/// THE one implementation. The universal dispatcher calls it whole, and the
/// array push arm ([`js_array_push_f64_spec_or_own`]) calls its two halves —
/// [`resolve_own_user_method`] and [`invoke_own_user_method`] — because it has
/// its own proof that the receiver owns the name. Two copies of this sequence
/// is how the next divergence gets introduced, and the difference between them
/// would be a wrong `this` or an unrooted method value, neither of which a
/// fixture reliably catches.
///
/// The receiver is passed to the callee as its `this` argument.
///
/// `recv` and `args` are READERS, not values: resolving the method can run an
/// own accessor's getter and allocate, so the receiver and arguments handed to
/// the call must be re-read from the caller's roots AFTER it. They are also
/// only read when there is an own user method to call — the overwhelmingly
/// common "no own method" answer no longer builds the argument vector the
/// dispatcher then discarded on every call (#10502).
///
/// # Safety
/// `recv` yields a NaN-boxed value and `args` NaN-boxed values, both read from
/// the caller's live roots.
pub(crate) unsafe fn call_own_user_method(
    recv: impl Fn() -> f64,
    name: &str,
    callee_text: Option<&str>,
    args: impl FnOnce() -> Vec<f64>,
) -> Option<f64> {
    let own = own_user_method_value(recv(), name, callee_text)?;
    // Neither reader allocates on the GC heap, so `own` is still live here;
    // `invoke_own_user_method` roots it before anything that can collect.
    Some(invoke_own_user_method(own, recv(), &args()))
}

/// The Call half of [`call_own_user_method`], for a method value already
/// resolved (and still live) at the call.
///
/// # Safety
/// `own` is a callable NaN-boxed value; `recv` and `args` are NaN-boxed
/// values live at the call.
unsafe fn invoke_own_user_method(own: f64, recv: f64, args: &[f64]) -> f64 {
    let root_scope = crate::gc::RuntimeHandleScope::new();
    let method_handle = root_scope.root_nanbox_f64(own);
    let recv_handle = root_scope.root_nanbox_f64(recv);
    let arg_handles = root_scope.root_nanbox_f64_slice(args);
    // Re-read AFTER rooting: resolving the method can move the heap.
    let refreshed = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&arg_handles);
    crate::closure::native_call_value_this(
        method_handle.get_nanbox_f64(),
        crate::closure::JsThis::from_f64(recv_handle.get_nanbox_f64()),
        refreshed.as_ptr(),
        refreshed.len(),
    )
}

/// Does the array behind `arr` OWN a property named `push`? Returns the LIVE
/// head when it does. Non-allocating, and never runs user code.
///
/// A null named layout (`ArrayHeader.named`) is the absence proof (#11021).
/// Every path that gives an array an own named property writes that layout: `array_named_property_set`
/// on both of its storages (the pairs reserve and the full-array fallback
/// table — `named_props::mark_array_descriptors`), and every
/// `Object.defineProperty` route (`array_object_ops`). It is monotone, and
/// growth carries it (`js_array_grow` copies `_reserved` to the new head). The
/// one named-property store that does NOT arm it is a regex result's inline
/// reserve, whose key set is fixed (`index`, `input`, `groups`, `indices`);
/// adding any other key materialises the reserve into pairs mode, which arms
/// the flag like every other install.
///
/// With the flag set this asks the two places an array's own `push` can live,
/// exactly as `Object.hasOwn`'s array arm does (`array_own_key_present`): the
/// accessor descriptors and the named properties. Asked by bytes, so an array
/// that merely carries an unrelated named property (`a.foo = 1`) pays two
/// lookups and no allocation.
///
/// Only a `GC_TYPE_ARRAY` receiver is answered. An object-backed Array
/// subclass reaches `js_array_push_f64_spec` only through a declared-type lie
/// (`const a: number[] = new MyArr()`), and keeps that behaviour.
unsafe fn array_owning_push(
    arr: *mut crate::array::ArrayHeader,
) -> Option<*mut crate::array::ArrayHeader> {
    let header = crate::value::addr_class::try_read_gc_header(arr as usize)?;
    if crate::gc_type_is_not_array!(header.obj_type) {
        return None;
    }
    // A forwarded head's own header is a stub's: the flag that matters is the
    // live head's, which is where a later install through any alias landed.
    let live = if header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        crate::array::clean_arr_ptr_mut(arr)
    } else {
        if (*arr).named.is_null() {
            return None;
        }
        arr
    };
    if live.is_null() || (*live).named.is_null() {
        return None;
    }
    let owns = crate::object::get_accessor_descriptor(live as usize, "push").is_some()
        || crate::array::array_named_property_get_by_name(live, "push").is_some();
    owns.then_some(live)
}

/// `arr.push(value)` from the slow arms of the `Expr::ArrayPush` lowering, with
/// an own `push` honoured (#11021).
///
/// # Why the inline tier needs no test of its own
///
/// Every inline push tier admits a receiver only with a null named layout
/// (`ArrayHeader.named`), where every own named property lives (see
/// [`array_owning_push`]). So an array that owns `push` can never take the
/// inline store: it fails admission and lands in a slow arm, and every slow arm
/// calls THIS. The hot path pays nothing — the absence proof rides the
/// instructions it already spends on `_reserved`.
///
/// # Why a second exit, and not a bail
///
/// `js_array_push_f64_spec` returns the new head, and the expression's value is
/// computed from the array's length afterwards, so a receiver that fails the
/// admission mask and is handed to it still runs the builtin: no bail from it
/// can carry an own method's return value. This entry has two exits instead:
///
/// * `*own_out = 0` and the new head's address — exactly
///   `js_array_push_f64_spec`, which the caller writes back and measures;
/// * `*own_out = 1` and the NaN-boxed bits of the METHOD's return, which the
///   caller's phi takes as the expression's value: no append happened, so
///   there is no head to write back and no length to recompute.
///
/// A borrowed builtin (`a.push = Array.prototype.push`) is not a user method
/// and takes the first exit; an own non-callable value throws `TypeError`
/// before anything is appended, as `Get` then `Call` requires.
///
/// # Safety
/// `arr` is the receiver's unboxed address; `value` is a NaN-boxed value;
/// `own_out` points at a writable `u32`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_array_push_f64_spec_or_own(
    arr: *mut crate::array::ArrayHeader,
    value: f64,
    own_out: *mut u32,
) -> u64 {
    if !own_out.is_null() {
        *own_out = 0;
    }
    // #11915: a modified `%Array.prototype%` (or `%Object.prototype%`) may
    // hold a replacement `push`; the real `Get` decides, through the shared
    // generic path. One load while pristine.
    if !crate::object::builtin_proto::pristine(crate::object::builtin_proto::BuiltinProto::Array)
        && let Some(bits) = push_patched_proto(arr, value, own_out)
    {
        return bits;
    }
    // The common case, in the one header probe `js_array_push_f64_spec` makes
    // anyway: a plain live array has no named layout, so it owns no named
    // property at all. Asking `array_owning_push` first cost the
    // local tail — whose EVERY push is this call — a second probe: +46
    // instructions per push on a captured receiver, measured.
    //
    // Everything else lives out of line, and that is measured too: with the
    // handle scope and the resolve/invoke halves inlined here, this entry paid
    // a frame of its own (+28 instructions per call on the same row, shipping
    // profile) and stopped inlining the plain push.
    if let Some(head) = crate::array::push_spec_if_plain(arr, value) {
        return head as u64;
    }
    push_or_own_declined(arr, value, own_out)
}

crate::cteval!(pure);
/// [`js_array_push_f64_spec_or_own`] whose receiver may be no Array at all.
///
/// `Expr::ArrayPush` is folded from the receiver's DECLARED type, and a
/// declared type is a hint: `const a: number[] = obj as any` hands the slow
/// arms an ordinary object (a class instance, an Array subclass instance, an
/// array-like with its own `push`). ECMA-262 has no fold: `a.push(v)` is
/// `Call(Get(a, "push"), a, [v])`. So a live `GC_TYPE_OBJECT` receiver takes
/// the real `Get` first: a user method (own or inherited) runs and its result
/// leaves through the own exit; a missing or non-callable `push` throws the
/// TypeError of the call; an Array subclass that does not override `push`
/// continues with the builtin append below.
///
/// An Array receiver is answered by the entry above, unchanged: the plain
/// push first, and the probe for a non-Array receiver only once that declined.
///
/// # Safety
/// As [`js_array_push_f64_spec_or_own`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_array_push_f64_spec_or_method(
    arr: *mut crate::array::ArrayHeader,
    value: f64,
    own_out: *mut u32,
) -> u64 {
    if !own_out.is_null() {
        *own_out = 0;
    }
    if !crate::object::builtin_proto::pristine(crate::object::builtin_proto::BuiltinProto::Array)
        && let Some(bits) = push_patched_proto(arr, value, own_out)
    {
        return bits;
    }
    if let Some(head) = crate::array::push_spec_if_plain(arr, value) {
        return head as u64;
    }
    if let Some(bits) = push_object_method(arr, value, own_out) {
        return bits;
    }
    push_or_own_declined(arr, value, own_out)
}

/// The `Get(recv, "push")` + `Call` of a receiver that is a live cell but no
/// Array (an ordinary object, a Map, a Set, a Date, a closure, a Symbol, a
/// typed array). `None` for an Array, a Proxy or a forwarded head, or when an
/// Array subclass selects the builtin.
#[cold]
#[inline(never)]
unsafe fn push_object_method(
    arr: *mut crate::array::ArrayHeader,
    value: f64,
    own_out: *mut u32,
) -> Option<u64> {
    // A typed array or buffer has no GC header (its registries answer): it
    // has no `push` (node: TypeError).
    let registered = crate::buffer::is_registered_buffer(arr as usize)
        || crate::typedarray_hook_slots::lookup_typed_array_kind(arr as usize).is_some();
    if !registered {
        let header = crate::value::addr_class::try_read_gc_header(arr as usize)?;
        // An Array (or a lazy one) and a Proxy are the callers' own; any other
        // cell (an ordinary object, a Map, a Set, a Date, a closure, a Symbol)
        // reads `push` from its own chain.
        if crate::gc_type_is_array!(header.obj_type)
            || header.obj_type == crate::gc::GC_TYPE_LAZY_ARRAY
            || header.obj_type == crate::gc::GC_TYPE_PROXY
            || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        {
            return None;
        }
    }
    let recv = crate::value::js_nanbox_pointer(arr as i64);
    // The builtin on an Array subclass is the callers' dense append. On any
    // other cell it is the generic algorithm, which only the call runs.
    let result = if crate::array::is_array_subclass_value(recv) {
        crate::object::builtin_proto::redirect_call(recv, b"push", &value, 1)?
    } else {
        crate::object::builtin_proto::complete_call(recv, b"push", &[value])
    };
    if !own_out.is_null() {
        *own_out = 1;
    }
    Some(result.to_bits())
}

/// [`js_array_push_f64_spec_or_own`] under a modified builtin prototype: the
/// method actually selected, through `builtin_proto::redirect_call`. `None`
/// when it is still the builtin, so the caller's plain push runs.
#[cold]
#[optimize(size)]
#[inline(never)]
unsafe fn push_patched_proto(
    arr: *mut crate::array::ArrayHeader,
    value: f64,
    own_out: *mut u32,
) -> Option<u64> {
    let live = crate::array::clean_arr_ptr_mut(arr);
    if live.is_null() {
        return None;
    }
    let recv = crate::value::js_nanbox_pointer(live as i64);
    let args = [value];
    let result = crate::object::builtin_proto::redirect_call(recv, b"push", args.as_ptr(), 1)?;
    if !own_out.is_null() {
        *own_out = 1;
    }
    Some(result.to_bits())
}

/// [`js_array_push_f64_spec_or_own`] for an ordinary array whose own
/// `[[Prototype]]` was replaced (`GC_ARRAY_CUSTOM_PROTO`): its `push` is the
/// one its chain holds, so the real `Get` selects it (a user prototype's
/// override, or an accessor's getter). `None` when that is still the builtin,
/// so the caller's plain push runs.
///
/// Without this a `number[]`-typed receiver that adopted
/// `Object.create(Array.prototype)` with its own `push` appended through the
/// builtin, while `map` and `indexOf` honoured the override (their checked
/// entries test the same bit).
unsafe fn push_custom_proto(
    arr: *mut crate::array::ArrayHeader,
    value: f64,
    own_out: *mut u32,
) -> Option<u64> {
    let header = crate::value::addr_class::try_read_gc_header(arr as usize)?;
    if crate::gc_type_is_not_array!(header.obj_type) {
        return None;
    }
    let live = crate::array::clean_arr_ptr_mut(arr);
    if live.is_null()
        || crate::array::array_object_flags_resolved(live) & crate::gc::GC_ARRAY_CUSTOM_PROTO == 0
    {
        return None;
    }
    push_patched_proto(live, value, own_out)
}

/// [`js_array_push_f64_spec_or_own`] for every receiver the plain push
/// declined: forwarded, carrying named properties or descriptors, sealed,
/// frozen, or not an ordinary array at all.
#[cold]
#[inline(never)]
unsafe fn push_or_own_declined(
    arr: *mut crate::array::ArrayHeader,
    value: f64,
    own_out: *mut u32,
) -> u64 {
    if let Some(proxy) = crate::array::array_ptr_as_proxy(arr) {
        let result = super::builtin_proto::redirect_call(proxy, b"push", &value, 1)
            .expect("a Proxy method always uses the generic call");
        if !own_out.is_null() {
            *own_out = 1;
        }
        return result.to_bits();
    }
    let Some(live) = array_owning_push(arr) else {
        if let Some(bits) = push_custom_proto(arr, value, own_out) {
            return bits;
        }
        return crate::array::push_spec_declined(arr, value) as u64;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(live as i64));
    let value = scope.root_nanbox_f64(value);
    // Get: resolving the method may run an own accessor's getter, so nothing
    // below may hold a value read before it.
    match resolve_own_user_method(recv.get_nanbox_f64(), "push", None) {
        Some(method) => {
            let method = scope.root_nanbox_f64(method);
            let result = invoke_own_user_method(
                method.get_nanbox_f64(),
                recv.get_nanbox_f64(),
                &[value.get_nanbox_f64()],
            );
            if !own_out.is_null() {
                *own_out = 1;
            }
            result.to_bits()
        }
        None => {
            let head = (recv.get_nanbox_u64() & crate::value::POINTER_MASK)
                as *mut crate::array::ArrayHeader;
            crate::array::js_array_push_f64_spec(head, value.get_nanbox_f64()) as u64
        }
    }
}

#[cfg(test)]
pub(crate) unsafe fn array_owning_push_for_test(
    arr: *mut crate::array::ArrayHeader,
) -> Option<*mut crate::array::ArrayHeader> {
    array_owning_push(arr)
}

// Called from generated code only, so release/LTO builds may otherwise strip
// the `#[unsafe(no_mangle)]` export.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ARRAY_PUSH_F64_SPEC_OR_OWN: unsafe extern "C" fn(
    *mut crate::array::ArrayHeader,
    f64,
    *mut u32,
) -> u64 = js_array_push_f64_spec_or_own;

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ARRAY_PUSH_F64_SPEC_OR_METHOD: unsafe extern "C" fn(
    *mut crate::array::ArrayHeader,
    f64,
    *mut u32,
) -> u64 = js_array_push_f64_spec_or_method;

#[cfg(test)]
mod interned_key_abi_tests {
    use super::*;

    #[test]
    fn own_override_predicate_uses_the_passed_interned_key() {
        let Some(_isolated) = crate::test_support::isolated_process_guard() else {
            return;
        };
        let _lock = crate::gc::global_side_table_test_lock();
        let _gc = crate::gc::GcSuppressScope::new();
        unsafe {
            let scope = crate::gc::RuntimeHandleScope::new();
            let object = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
            let present = crate::string::canonical_key(b"present");
            let absent = crate::string::canonical_key(b"absent");
            let present_value = f64::from_bits(crate::JSValue::string_ptr(present).bits());
            let absent_value = f64::from_bits(crate::JSValue::string_ptr(absent).bits());

            object
                .with_mut_ptr(|obj| crate::object::js_object_set_field_by_name(obj, present, 17.0));
            PERRY_OWN_NAMED_PROP_INSTALLED.store(1, Ordering::Relaxed);
            let recv = object.with_mut_ptr(|obj: *mut crate::object::ObjectHeader| {
                crate::value::js_nanbox_pointer(obj as i64)
            });

            assert_eq!(js_receiver_may_own_named_method(recv, present_value), 1);
            assert_eq!(js_receiver_may_own_named_method(recv, absent_value), 0);
        }
    }
}
