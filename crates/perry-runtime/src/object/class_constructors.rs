//! Per-template constructor replay for class EXPRESSIONS used as values
//! (issue #1787, epic #1785 / design #1772).
//!
//! Split out of `object/class_registry.rs` to keep that file under the 2,000-
//! line CI gate. Holds the `CLASS_CONSTRUCTORS` registry, its registration
//! entry point, and the replay helper invoked by the heap-class-object arm of
//! `js_new_function_construct`.

use crate::object::class_image::{ConstructorFlagTable, ConstructorTable, ImageTable};
use crate::object::class_registry::dispatch::MethodParams;
use std::collections::HashMap;
use std::sync::RwLock;

use super::ObjectHeader;
use super::class_registry::call_vtable_method;

mod entry;
use entry::{call_class_object_captured_entry, call_class_object_constructor_entry};

/// Replace the capture array carried by one heap class-expression value.
/// Invalid/undefined owners are intentional no-ops: the lowering emits guarded
/// refresh sites along every assignment path, including paths that skipped the
/// corresponding class expression.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_CLASS_OBJECT_REFRESH_CAPTURE_VALUES: extern "C" fn(f64, i64, f64) =
    js_class_object_refresh_capture_values;

#[unsafe(no_mangle)]
pub extern "C" fn js_class_object_refresh_capture_values(
    class_value: f64,
    key: i64,
    captures: f64,
) {
    if key == 0 || !super::class_registry::is_class_object_value(class_value) {
        return;
    }
    let object = crate::value::JSValue::from_bits(class_value.to_bits())
        .as_pointer::<ObjectHeader>() as *mut ObjectHeader;
    if object.is_null() {
        return;
    }
    // The capture list is no property of the program: `Object.freeze(C)` does
    // not fix it. A frozen class object keeps its array and takes the values.
    let frozen = unsafe {
        crate::value::addr_class::try_read_gc_header(object as usize)
            .is_some_and(|header| header._reserved & crate::gc::OBJ_FLAG_FROZEN != 0)
    };
    if frozen {
        if let (Some(held), Some(current)) = (capture_array(class_value), array_of(captures)) {
            let len =
                crate::array::js_array_length(held).min(crate::array::js_array_length(current));
            for index in 0..len {
                let value = crate::array::js_array_get_f64(current, index);
                crate::array::js_array_set_f64(held, index, value);
            }
        }
        return;
    }
    super::js_object_set_field_by_name(object, key as *const crate::StringHeader, captures);
}

fn array_of(value: f64) -> Option<*mut crate::array::ArrayHeader> {
    let value = crate::value::JSValue::from_bits(value.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let array = value.as_pointer::<crate::array::ArrayHeader>();
    (!array.is_null()).then_some(array as *mut crate::array::ArrayHeader)
}

/// The capture list a class object carries.
fn capture_array(class_value: f64) -> Option<*mut crate::array::ArrayHeader> {
    array_of(super::js_object_get_own_field_or_undef(
        class_value,
        b"__perry_ctor_caps".as_ptr(),
        17,
    ))
}

/// Read a static method capture from the actual receiver when it is a fresh
/// class-expression object, falling back to the declaration/template snapshot
/// for ordinary class refs. The per-object path preserves explicit
/// `undefined` slots and therefore never consults a later evaluation's
/// name-keyed state.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_CLASS_CAPTURE_VALUE_FOR_RECEIVER: extern "C" fn(f64, u32, u32) -> f64 =
    js_class_capture_value_for_receiver;

#[unsafe(no_mangle)]
pub extern "C" fn js_class_capture_value_for_receiver(
    receiver: f64,
    class_id: u32,
    index: u32,
) -> f64 {
    // A static method's outer lexical captures belong to the class evaluation
    // that created the method value, not to an arbitrary receiver supplied by
    // Function.prototype.call/apply. Dispatch restores that evaluated class
    // either as the private lexical brand (method-value dispatch) or as the
    // static private owner (ordinary static dispatch); prefer it when present.
    //
    // #11200 / #10911: the candidate is not necessarily an evaluation of
    // `class_id` itself. An INHERITED static reached through a subclass
    // (`Sub.make()` running `Base.make`) is dispatched with the SUBCLASS as
    // receiver and owner, and the subclass's own `__perry_ctor_caps` is laid
    // out for the subclass's capture list -- reading `index` from it returned
    // an unrelated binding (mongodb's `CursorResponse.make` saw an object
    // where `isErrorResponse` belonged). And a top-level `class A extends
    // f()` is a ClassRef with no caps at all, so its inherited capturing
    // statics fell through to the template snapshot, which a class
    // EXPRESSION never registers (`undefined`). Only an evaluation of the
    // declaring template owns these slots: walk each candidate's heritage to
    // it, and when none is reachable use the declaration snapshot -- never
    // another class's array.
    let candidates = [
        super::field_get_set::running_evaluation_value(class_id, receiver),
        super::static_private_owner_for(receiver, class_id),
        Some(receiver),
    ];
    for candidate in candidates.into_iter().flatten() {
        if let Some(owner) = capture_owner_for_template(candidate, class_id) {
            // The first evaluation is no class object: its captures are the
            // declaration snapshot.
            return (owner.to_bits() == candidate.to_bits()
                || super::class_registry::is_class_object_value(owner))
            .then(|| class_object_capture_slot(owner, index))
            .flatten()
            .unwrap_or_else(|| js_class_capture_value(class_id, index));
        }
    }
    js_class_capture_value(class_id, index)
}

/// The class evaluation of template `class_id` that `start` (a class object or
/// a declaration ClassRef) is, or inherits from. Each hop prefers the
/// per-evaluation pinned parent and falls back to the template-keyed dynamic
/// heritage, the same order `instanceof`'s `class_chain_reaches_dynamic` walks.
/// A ClassRef of `class_id` as `start` answers `None`: a declaration's captures
/// live in its decl-site snapshot, not on an object. As an ancestor it is the
/// evaluation the heritage names when it is the declaration's first one; `None`
/// would let the caller go on to a parent of another evaluation.
pub(crate) fn capture_owner_for_template(start: f64, class_id: u32) -> Option<f64> {
    let mut current = start;
    for hop in 0..64 {
        let cid = if super::class_registry::is_class_object_value(current) {
            let object =
                crate::value::JSValue::from_bits(current.to_bits()).as_pointer::<ObjectHeader>();
            if object.is_null() {
                return None;
            }
            let cid = crate::object::object_member_class_id(object);
            if cid == class_id {
                return Some(current);
            }
            if let Some(parent) = super::class_registry::class_object_pinned_parent(object) {
                current = parent;
                continue;
            }
            cid
        } else {
            let cid = super::class_ref_id(current)?;
            if cid == class_id {
                return (hop > 0 && super::class_value::class_value_is_first_evaluation(cid))
                    .then(|| super::class_value::class_value(cid));
            }
            cid
        };
        if cid == 0 {
            return None;
        }
        let parent = super::class_registry::parent_static::template_dynamic_parent_value(cid);
        if parent.to_bits() == current.to_bits() {
            return None;
        }
        current = parent;
    }
    None
}

/// Slot `index` of a class evaluation's own `__perry_ctor_caps` array, when it
/// carries one that long. `class_value` must already be a verified class object
/// (`capture_owner_for_template` only answers with one), so this does not
/// repeat that registry check on the static-method prologue's hot path.
fn class_object_capture_slot(class_value: f64, index: u32) -> Option<f64> {
    let array = capture_array(class_value)?;
    if index >= crate::array::js_array_length(array) {
        return None;
    }
    Some(crate::array::js_array_get_f64(array, index))
}

pub(crate) fn class_object_capture_count(class_value: f64) -> u32 {
    capture_array(class_value).map_or(0, |array| crate::array::js_array_length(array))
}

pub(crate) fn class_capture_count(class_id: u32) -> u32 {
    CLASS_CAPTURE_VALUES.with(|m| m.borrow().get(&class_id).map_or(0, |v| v.len() as u32))
}

/// Capture `index` of the evaluation of `class_id` that `evaluation` names: a
/// class object, or the class's own value for the first one.
pub(crate) fn evaluation_capture_value(evaluation: f64, class_id: u32, index: u32) -> f64 {
    super::class_registry::is_class_object_value(evaluation)
        .then(|| class_object_capture_slot(evaluation, index))
        .flatten()
        .unwrap_or_else(|| js_class_capture_value(class_id, index))
}

/// #1787: per-template constructor function pointers, keyed by the
/// compile-time class_id. The value is `(fn_ptr, total_param_count)`:
/// `fn_ptr` is the standalone `<prefix>__<class>_constructor` LLVM symbol
/// (signature `double(double this, double arg0, ...)` — the same shape as a
/// vtable method, so `call_vtable_method` invokes it), and `total_param_count`
/// is the constructor's full arity (user params plus the synthesized
/// `__perry_cap_<id>` capture params appended by `synthesize_class_captures`).
///
/// Consulted only by the heap-class-object (`OBJECT_TYPE_CLASS`) arm of
/// `js_new_function_construct`: a class EXPRESSION evaluated as a value
/// (`const A = mk(...); new A()`) can't have its constructor inlined at the
/// `new` site (the callee is a runtime value, and the captured environment
/// lived at the evaluation site, not the construction site). So the
/// per-evaluation captures are snapshotted onto the class object (as the
/// `__perry_ctor_caps` own array) and the constructor is replayed here.
/// Top-level class DECLARATIONS keep the INT32 class-ref `new` path and do not
/// consult this table, so registering every class's constructor is
/// behavior-neutral for them.
pub static CLASS_CONSTRUCTORS: ImageTable<RwLock<Option<ConstructorTable>>> =
    ImageTable::new(|image| &image.constructors);

/// #1787: register a class's standalone constructor in `CLASS_CONSTRUCTORS`,
/// keyed by the (template) class_id, so `new <classObjectValue>()` can replay
/// the constructor / field initializers on a dynamically-allocated instance.
/// Emitted by codegen at module init alongside the vtable registration.
/// `sig_caps` (#5957): how many of the ctor's TRAILING params are synthesized
/// `__perry_cap_*` capture params IN THE SIGNATURE. The construct dispatchers
/// used to derive the user/cap split from the decl-site SNAPSHOT length —
/// wrong for dynamic-parent classes whose ctors compile CAPLESS signatures
/// (parent fetched via the per-cid registry) while a snapshot IS registered
/// (extends-expr refs join the capture union): the subtraction ate user args
/// (`new WrappedLogged("alpha")` bound the mixin ctor's `seed` to undefined).
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_register_class_constructor(
    class_id: i64,
    func_ptr: i64,
    param_count: i64,
    sig_caps: i64,
) {
    if class_id == 0 || func_ptr == 0 {
        return;
    }
    let mut guard = CLASS_CONSTRUCTORS.write().unwrap();
    if guard.is_none() {
        *guard = Some(crate::fast_hash::new_ptr_hash_map());
    }
    guard.as_mut().unwrap().insert(
        class_id as u32,
        (func_ptr as usize, param_count as u32, sig_caps as u32),
    );
}

/// Look up a class's registered constructor
/// `(fn_ptr, total_param_count, sig_cap_count)`.
pub(crate) fn lookup_class_constructor(class_id: u32) -> Option<(usize, u32, u32)> {
    CLASS_CONSTRUCTORS
        .read()
        .ok()?
        .as_ref()?
        .get(&class_id)
        .copied()
}

/// Per-class-id flags for a registered standalone constructor: whether its
/// trailing param is the HIR-synthesized `arguments` slot and/or a user rest
/// param (`constructor(a, ...rest)`). The `arguments` slot must receive ALL
/// call args (packed from index 0) whereas a user rest slot receives only the
/// args from the rest position onward — the same distinction `call_vtable_
/// method` draws via `has_synthetic_arguments` / `has_rest`. Registered by
/// codegen (`js_register_class_constructor_flags`) alongside the ctor itself so
/// the `super(...spread)` apply path (`js_super_construct_apply`) can forward
/// the flat spread args and let `call_vtable_method` pack the trailing slot
/// correctly. Absent entry ⇒ neither flag (a plain fixed-arity ctor).
static CLASS_CONSTRUCTOR_FLAGS: ImageTable<RwLock<Option<ConstructorFlagTable>>> =
    ImageTable::new(|image| &image.constructor_flags);

/// Codegen FFI: record `(has_synthetic_arguments, has_rest)` for a class
/// ctor, and `rest_fixed` — the parameters before its first trailing array
/// (`-1` when the constructor has none). See [`CLASS_CONSTRUCTOR_FLAGS`].
#[unsafe(no_mangle)]
pub extern "C" fn js_register_class_constructor_flags(
    class_id: i64,
    has_synthetic_arguments: i64,
    has_rest: i64,
    rest_fixed: i64,
) {
    if class_id == 0 {
        return;
    }
    let mut guard = CLASS_CONSTRUCTOR_FLAGS.write().unwrap();
    if guard.is_none() {
        *guard = Some(crate::fast_hash::new_ptr_hash_map());
    }
    guard.as_mut().unwrap().insert(
        class_id as u32,
        (
            has_synthetic_arguments != 0,
            has_rest != 0,
            u32::try_from(rest_fixed).ok(),
        ),
    );
}

/// Keepalive anchor (generated-code-only callee).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_REGISTER_CLASS_CONSTRUCTOR_FLAGS: extern "C" fn(i64, i64, i64, i64) =
    js_register_class_constructor_flags;

/// Look up a class ctor's `(has_synthetic_arguments, has_rest, rest_fixed)`.
fn lookup_class_constructor_flags(class_id: u32) -> (bool, bool, Option<u32>) {
    CLASS_CONSTRUCTOR_FLAGS
        .read()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(&class_id).copied()))
        .unwrap_or((false, false, None))
}

/// Bind the USER parameter slots of `ctor_cid`'s registered constructor (every
/// slot before its trailing `__perry_cap_*` params) from a construct call's
/// full argument list.
///
/// Codegen lowers the trailing array parameters as
/// `[fixed..., user_rest?, synthesized_arguments?]` and registers the position
/// of the first one with the class's constructor flags
/// (`js_register_class_constructor_flags`). The flags say which arrays
/// follow: a user rest receives the arguments from that position on, the
/// synthesized `arguments` slot receives EVERY argument.
///
/// #10484: the dynamic construct paths used to pack only a user-rest tail at
/// that position, so a constructor reading `arguments` saw just the arguments
/// past its declared parameters. `new K("x")` for `constructor(p, q)` reported
/// `arguments.length === 0`, which is how undici's `new Request(url)` failed
/// its own `argumentLengthCheck(arguments, 1)`.
///
/// The returned words are not rooted. Callers hand them to the constructor call
/// without allocating in between.
unsafe fn constructor_user_arg_slots(
    ctor_cid: u32,
    user_params: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> crate::gc::HeldValues {
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    let arg = |i: usize| {
        if !args_ptr.is_null() && i < args_len {
            *args_ptr.add(i)
        } else {
            undef
        }
    };
    let (has_synth, flagged_rest, rest_fixed) = lookup_class_constructor_flags(ctor_cid);
    // An unflagged registration is a plain `constructor(a, ...rest)`.
    let has_rest = flagged_rest || !has_synth;
    let trailing = usize::from(has_rest) + usize::from(has_synth);
    let Some(fixed) = rest_fixed
        .map(|fixed| fixed as usize)
        .filter(|fixed| fixed + trailing <= user_params)
    else {
        return (0..user_params).map(arg).collect();
    };

    let scope = crate::gc::RuntimeHandleScope::new();
    let supplied: crate::gc::HeldValues = (0..args_len).map(arg).collect();
    let supplied_handles = scope.root_nanbox_f64_slice(&supplied);
    let user_rest = has_rest.then(|| {
        let refreshed =
            crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&supplied_handles);
        let tail = &refreshed[fixed.min(refreshed.len())..];
        scope.root_nanbox_f64(crate::closure::build_rest_array(tail, false))
    });
    let arguments = has_synth.then(|| {
        let refreshed =
            crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&supplied_handles);
        scope.root_nanbox_f64(crate::closure::build_rest_array(&refreshed, true))
    });

    let mut slots = crate::gc::HeldValues::with_capacity(user_params);
    for i in 0..fixed {
        slots.push(
            supplied_handles
                .get(i)
                .map_or(undef, |handle| handle.get_nanbox_f64()),
        );
    }
    slots.extend(user_rest.map(|handle| handle.get_nanbox_f64()));
    slots.extend(arguments.map(|handle| handle.get_nanbox_f64()));
    slots
}

crate::perry_thread_local! {
    /// Decl-site snapshots of a function-nested class DECLARATION's captured
    /// outer locals, keyed by class_id. Filled by the codegen-emitted
    /// `js_class_register_capture_values` call at the class's source-order
    /// declaration position (parallel to `js_register_class_parent_dynamic`),
    /// consumed by `replay_registered_class_constructor` so dynamic
    /// construction of the class VALUE (`exports.C = C; new mod.C()` — the
    /// webpack / vendored-zod bundle pattern) fills the synthesized
    /// `__perry_cap_<id>` ctor params. Re-running the enclosing function
    /// overwrites the snapshot (last-definition-wins) — exact for the
    /// run-once module-factory pattern these bundles use; class EXPRESSIONS
    /// keep their per-evaluation `__perry_ctor_caps` snapshot instead.
    static CLASS_CAPTURE_VALUES: std::cell::RefCell<HashMap<u32, Vec<u64>>> =
        std::cell::RefCell::new(HashMap::new());
}

/// Codegen FFI: snapshot `len` capture values for `class_id`. See
/// [`CLASS_CAPTURE_VALUES`].
///
/// # Safety
/// `values_ptr` must point at `len` readable f64 slots.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_class_register_capture_values(
    class_id: u32,
    values_ptr: *const f64,
    len: usize,
) {
    if class_id == 0 || values_ptr.is_null() {
        return;
    }
    // Every evaluation of a capturing class registers its snapshot: refill
    // the template's entry in place rather than allocate a new one.
    CLASS_CAPTURE_VALUES.with(|m| {
        let mut m = m.borrow_mut();
        let values = m.entry(class_id).or_default();
        values.clear();
        values.extend((0..len).map(|i| (*values_ptr.add(i)).to_bits()));
    });
}

/// Keepalive anchor for the auto-optimize whole-program build —
/// `js_class_register_capture_values` is a generated-code-only callee.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_CLASS_REGISTER_CAPTURE_VALUES: unsafe extern "C" fn(u32, *const f64, usize) =
    js_class_register_capture_values;

/// GC root scan for the capture-value snapshots (registered alongside the
/// other runtime mutable-root scanners in `gc::mod`).
pub fn scan_class_capture_value_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    CLASS_CAPTURE_VALUES.with(|m| {
        let mut m = m.borrow_mut();
        for values in m.values_mut() {
            for bits in values.iter_mut() {
                visitor.visit_nanbox_u64_slot(bits);
            }
        }
    });
}

/// Forget the decl-site capture snapshots of the class ids in `[begin, end)`
/// (their values belong to a realm the embedder is done with). Returns how
/// many were forgotten.
pub(crate) fn forget_class_capture_values_in_range(begin: u32, end: u32) -> usize {
    CLASS_CAPTURE_VALUES.with(|m| {
        let mut m = m.borrow_mut();
        let before = m.len();
        m.retain(|&class_id, _| class_id < begin || class_id >= end);
        before - m.len()
    })
}

/// The decl-site capture snapshot for `class_id`, if one was registered.
fn class_capture_values(class_id: u32) -> Option<Vec<u64>> {
    let values = class_capture_words(class_id)?;
    for bits in &values {
        crate::thread::refuse_other_agent_capture(f64::from_bits(*bits));
    }
    Some(values)
}

/// Whether the own constructor of `class_id` takes its arguments one by one,
/// with no array built for a rest parameter or `arguments`, and is not the
/// implicit derived one.
pub(crate) fn constructor_takes_plain_arguments(class_id: u32) -> bool {
    lookup_class_constructor_flags(class_id).2.is_none()
        && super::class_registry::declarations::class_declaration(class_id).is_none_or(|d| {
            d.flags & super::class_registry::declarations::CLASS_DECL_DEFAULT_DERIVED == 0
        })
}

/// Fill `slots` from the capture snapshot of `class_id`, `undefined` past its
/// end.
pub(crate) fn copy_class_captures(class_id: u32, slots: &mut [f64]) {
    let foreign = CLASS_CAPTURE_VALUES.with(|m| {
        let m = m.borrow();
        let values = m.get(&class_id).map_or(&[][..], |v| v.as_slice());
        for (i, slot) in slots.iter_mut().enumerate() {
            *slot = f64::from_bits(
                values
                    .get(i)
                    .copied()
                    .unwrap_or(crate::value::TAG_UNDEFINED),
            );
        }
        values.contains(&crate::codegen_abi::TAG_OTHER_AGENT)
    });
    if foreign {
        // Throws, with the snapshot no longer borrowed.
        crate::thread::refuse_other_agent_capture(f64::from_bits(
            crate::codegen_abi::TAG_OTHER_AGENT,
        ));
    }
}

/// The same with the words a perry/thread worker may not read.
pub(crate) fn class_capture_words(class_id: u32) -> Option<Vec<u64>> {
    CLASS_CAPTURE_VALUES.with(|m| m.borrow().get(&class_id).cloned())
}

/// Append slot `index` to the snapshot a perry/thread worker starts with.
pub(crate) fn set_class_capture_value(class_id: u32, index: usize, bits: u64) {
    CLASS_CAPTURE_VALUES.with(|m| {
        let mut m = m.borrow_mut();
        let values = m.entry(class_id).or_default();
        values.truncate(index);
        values.push(bits);
    });
}

/// Codegen FFI: read one slot of a class's decl-site capture snapshot —
/// STATIC method prologue rebinds (statics have no instance to carry the
/// `__perry_cap_*` fields). Absent snapshot/slot reads `undefined`.
#[unsafe(no_mangle)]
pub extern "C" fn js_class_capture_value(class_id: u32, index: u32) -> f64 {
    let value = CLASS_CAPTURE_VALUES.with(|m| {
        m.borrow()
            .get(&class_id)
            .and_then(|v| v.get(index as usize).copied())
            .map(f64::from_bits)
            .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED))
    });
    crate::thread::refuse_other_agent_capture(value)
}

/// #5437: read one slot of a class's decl-site capture snapshot, falling back
/// to `fallback` (the value the `new`-site appended as the capture arg) when
/// NO snapshot was registered for `class_id`.
///
/// The W6 fix (member-/bare-`new` of a function-nested capturing class) prefers
/// the authoritative decl-site snapshot over the `new`-site appended cap arg
/// because the bundle's multi-level capture chain can materialize a mis-boxed
/// value into that appended arg. But the snapshot only exists for classes that
/// reach the `RegisterClassCaptures` decl-site. An inline anonymous class
/// (`new class { m(){ return capturedLocal } }`) capturing a local whose
/// initializer derives from a `require(...)` result has NO registered snapshot
/// — so the bare snapshot read returned `undefined`, dropping the (correct)
/// appended cap arg. Falling back to `fallback` when the snapshot is absent
/// keeps W6 (snapshot wins when present) while restoring the appended value for
/// the snapshot-less case.
#[unsafe(no_mangle)]
pub extern "C" fn js_class_capture_value_or(class_id: u32, index: u32, fallback: f64) -> f64 {
    let value = CLASS_CAPTURE_VALUES.with(|m| {
        match m.borrow().get(&class_id) {
            // A snapshot exists for this class. The recorded slot is
            // authoritative WHEN IT HOLDS A REAL VALUE (W6: the bundle's
            // multi-level capture chain can materialize a mis-boxed value into
            // the `new`-site appended `fallback`, so the decl-site snapshot of
            // a stable require-result must win over it).
            //
            // #5437 (hoisted-class stale snapshot): the decl-site snapshot is
            // taken at the class's DECLARATION position — and because class
            // declarations hoist to the top of the enclosing function body,
            // that runs BEFORE a captured local assigned LATER in the same body
            // (`class f { m(){ return cache } } const cache = a || await foo()`
            // — the `RegisterClassCaptures` statement is emitted before the
            // captured local's `Let` binding). At that point the captured slot
            // is still `undefined` (TDZ), so the snapshot recorded `undefined`
            // while the bare-`new f(LocalGet…)` site appended the CORRECT
            // post-assignment local. Returning the `undefined` snapshot dropped
            // that live value — every method reading the captured local then
            // saw `undefined` (e.g. `cache.get(…)` → `Cannot read properties of
            // undefined`).
            //
            // Resolve by SLOT value: an `undefined` snapshot slot carries no
            // information, so fall back to the `new`-site appended value; a slot
            // holding a real value stays authoritative (keeps W6). An entirely
            // absent slot (out-of-range index) also falls back. Same shape as
            // the require-derived getSpan fix (no snapshot → fallback), extended
            // to the snapshot-present-but-`undefined`-slot case.
            //
            // #5437 (captured-`undefined` tag-loss, Next.js dynamic/API routes):
            // a capture whose value is *genuinely* `undefined` (the bundle's
            // `let t_ = process.env.X ? fn : void 0` debug logger, `undefined`
            // by default) records `TAG_UNDEFINED` in the snapshot — which is the
            // CORRECT value, not a TDZ artifact. At giant-module scale the
            // `new`-site appended `fallback` for that same capture materializes
            // as a tag-stripped raw word `0x0000_0000_0000_0001` (the low bits of
            // `TAG_UNDEFINED` with the `0x7FFC` NaN-box tag stripped by a
            // multi-level capture mis-box). Blindly preferring that `fallback`
            // over the `undefined` snapshot handed `t_` the non-callable `0x1`,
            // so `null == t_` was false → `t_(…)` was called → "value is not a
            // function" → route init aborted → HTTP 500.
            //
            // A legitimate captured value is ALWAYS either NaN-boxed (top 16 bits
            // ≥ 0x7FF9 for ptr/string/int32/bigint/SSO/special) or a normal
            // IEEE-754 double (non-zero biased exponent). A `fallback` whose top
            // 16 bits are all zero is therefore a tag-stripped/mis-boxed raw word,
            // NEVER a real captured JSValue — so it must not override the
            // snapshot. When the snapshot slot is `undefined` and the fallback is
            // such a corrupt word, the snapshot's `undefined` is authoritative.
            // (A valid fallback over an `undefined` snapshot still wins, keeping
            // the hoisted-class/TDZ fix above.)
            Some(v) => match v.get(index as usize).copied() {
                Some(bits) if bits != crate::value::TAG_UNDEFINED => f64::from_bits(bits),
                slot => {
                    if fallback_is_tag_stripped(fallback) {
                        // Corrupt fallback — trust the snapshot (its `undefined`
                        // for an undefined-valued capture, or `undefined` for an
                        // absent slot).
                        f64::from_bits(slot.unwrap_or(crate::value::TAG_UNDEFINED))
                    } else {
                        fallback
                    }
                }
            },
            // No snapshot registered: use the `new`-site appended cap value —
            // unless it is a tag-stripped/mis-boxed raw word, in which case the
            // only safe interpretation is `undefined` (calling a `0x1` throws).
            None => {
                if fallback_is_tag_stripped(fallback) {
                    f64::from_bits(crate::value::TAG_UNDEFINED)
                } else {
                    fallback
                }
            }
        }
    });
    crate::thread::refuse_other_agent_capture(value)
}

/// #5437 (cross-module member-`new`, param-first): inverse of
/// `js_class_capture_value_or` — the LIVE `param` (the value the `new`-site
/// appended as the capture arg) wins WHENEVER IT IS PRESENT; the decl-site
/// snapshot is only consulted when `param` is `undefined`.
///
/// This is the correct policy for the synthesized constructor's capture
/// rebind. A SAME-module `new C(...)` supplies the current (possibly mutated)
/// outer as `param` — and that must NOT be overridden by a stale decl-site
/// snapshot taken when the class was declared:
///
/// ```ignore
/// let x = "a"; class C { constructor(){ this.x = x } } x = "b"; new C();
/// // node: this.x === "b" (the live param), NOT the "a" decl-site snapshot.
/// ```
///
/// A CROSS-MODULE `new ns.C(...)` routes to the runtime construct path
/// (`construct_registered_class_ref`) which supplies NO capture args, so the
/// synthesized cap param arrives `undefined`. In that case — and only that
/// case — we recover the captured value from the class's own decl-site
/// snapshot (the ctor body is compiled in the class's home module, so
/// `class_id` resolves to the real registered snapshot there). If no snapshot
/// (or no slot) exists either, the result is `undefined` — same as the param.
#[unsafe(no_mangle)]
pub extern "C" fn js_param_or_class_capture_value(param: f64, class_id: u32, index: u32) -> f64 {
    if param.to_bits() != crate::value::TAG_UNDEFINED {
        return param;
    }
    // param is `undefined` (cross-module construct dropped the cap arg):
    // recover from the decl-site snapshot when one is registered for this
    // class; otherwise stay `undefined`.
    let value = CLASS_CAPTURE_VALUES.with(|m| {
        m.borrow()
            .get(&class_id)
            .and_then(|v| v.get(index as usize).copied())
            .map(f64::from_bits)
            .unwrap_or(param)
    });
    crate::thread::refuse_other_agent_capture(value)
}

/// A legitimate JSValue is either NaN-boxed (top 16 bits ≥ 0x7FF9 — the boxed
/// tags: SSO/BIGINT/special/POINTER/INT32/STRING) or a normal IEEE-754 double.
/// A NON-ZERO value whose top 16 bits are all zero is a positive subnormal
/// (< 2^-996) — a magnitude no program meaningfully captures — and is in
/// practice the `0x7FFC_…_0001 → 0x0000_…_0001` signature of a captured
/// `undefined` (or any heap pointer) that lost its NaN-box tag through a
/// low-bits extraction at giant-module scale. Such a word is never a real
/// captured value, so the capture-snapshot fallback must reject it. See #5437.
///
/// `+0.0`/`-0.0` are excluded: the number `0` is a legitimate captured value
/// (its bits are `0x0000_…_0000` / `0x8000_…_0000`, the latter has a non-zero
/// top 16), and a TDZ fallback that is genuinely `0` must still win.
#[inline]
pub(crate) fn fallback_is_tag_stripped(fallback: f64) -> bool {
    let bits = fallback.to_bits();
    (bits >> 48) == 0 && bits != 0
}

/// Keepalive anchors (generated-code-only callees).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_CLASS_CAPTURE_VALUE: extern "C" fn(u32, u32) -> f64 = js_class_capture_value;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_CLASS_CAPTURE_VALUE_OR: extern "C" fn(u32, u32, f64) -> f64 =
    js_class_capture_value_or;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_PARAM_OR_CLASS_CAPTURE_VALUE: extern "C" fn(f64, u32, u32) -> f64 =
    js_param_or_class_capture_value;

/// `super(...spread)` — invoke the closest registered ancestor constructor
/// of `child_cid` on the EXISTING `this`, with args from the materialized
/// `args_array` (dynamic count; the inline-super path needs a static arg
/// list). The ancestor's trailing `__perry_cap_*` params are filled from
/// its decl-site snapshot, mirroring `replay_registered_class_constructor`.
/// Returns what that constructor returned: an object replaces `this`.
///
/// # Safety
/// `this_value`/`args_array` must be valid NaN-boxed heap pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_super_construct_apply(
    child_cid: u32,
    this_value: f64,
    args_array: f64,
) -> f64 {
    let new_target_scope = crate::gc::RuntimeHandleScope::new();
    let _new_target = crate::object::SuperNewTargetScope::bind(&new_target_scope, this_value);

    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    let this_raw = (this_value.to_bits() & crate::value::POINTER_MASK) as i64;
    if this_raw == 0 {
        return undef;
    }
    let arr =
        (args_array.to_bits() & crate::value::POINTER_MASK) as *const crate::array::ArrayHeader;
    // A replayed class expression has an exact, per-evaluation heritage edge.
    // Resolve it before consulting the template-wide class-id registry: two
    // evaluations of one template can form a parent chain, while the registry
    // can retain only the most recently registered edge. Reusing that edge at
    // every level re-enters the same constructor forever (#10660).
    if let Some(parent_value) =
        crate::object::class_registry::active_class_evaluation_parent(child_cid)
    {
        let n = if arr.is_null() {
            0
        } else {
            crate::array::js_array_length(arr)
        } as usize;
        let args: crate::gc::HeldValues = (0..n)
            .map(|i| crate::array::js_array_get_f64(arr, i as u32))
            .collect();
        if crate::object::class_registry::is_class_object_value(parent_value) {
            let parent_ptr = crate::value::JSValue::from_bits(parent_value.to_bits())
                .as_pointer::<ObjectHeader>();
            if !parent_ptr.is_null() {
                let parent_cid = crate::object::object_member_class_id(parent_ptr);
                if parent_cid != 0 {
                    return replay_class_object_super_constructor(
                        parent_value,
                        parent_cid,
                        this_raw as *mut ObjectHeader,
                        args.as_ptr(),
                        args.len(),
                    );
                }
            }
        }
        let parent_cid = crate::object::class_registry::dynamic_value_class_id(parent_value);
        if parent_cid != 0 {
            return run_class_constructor_on_this_flat(
                parent_cid,
                this_raw,
                args.as_ptr(),
                args.len(),
            );
        }
    }
    let mut cur = crate::object::get_parent_class_id(child_cid).unwrap_or(0);
    let mut depth = 0usize;
    while cur != 0 && depth < 64 {
        if matches!(
            cur,
            crate::native_class_ids::NET_SOCKET | crate::native_class_ids::NET_SERVER
        ) {
            let options = if arr.is_null() {
                undef
            } else {
                crate::array::js_array_get_f64(arr, 0)
            };
            let callback = if arr.is_null() {
                undef
            } else {
                crate::array::js_array_get_f64(arr, 1)
            };
            crate::object::native_module_dispatch::js_net_subclass_init(
                crate::value::js_nanbox_pointer(this_raw),
                options,
                callback,
                u32::from(cur == crate::native_class_ids::NET_SERVER),
            );
            return undef;
        }
        if let Some((ctor_ptr, total_params, sig_caps)) = lookup_class_constructor(cur) {
            let caps = class_capture_values(cur).unwrap_or_default();
            // #5957: split user/cap slots from the SIGNATURE cap count, NOT the
            // decl-site snapshot length. A dynamic-parent ctor compiles a
            // CAPLESS signature (sig_caps == 0) yet may have a registered
            // snapshot (extends-expr refs joined the capture union) — the old
            // `total - caps.len()` ate user args (`new WrappedLogged("alpha")`
            // bound the mixin ctor's `seed` to undefined).
            let user_params = (total_params as usize).saturating_sub(sig_caps as usize);
            let n = if arr.is_null() {
                0
            } else {
                crate::array::js_array_length(arr)
            } as usize;
            let (has_synth, has_rest_flag, _) = lookup_class_constructor_flags(cur);
            let (final_args, call_synth, call_rest) = if sig_caps == 0 {
                // No signature cap params: #6018's synth/rest handling applies
                // cleanly — forward all spread args flat and let
                // `call_vtable_method` pack the trailing synthesized-`arguments`
                // (from index 0) or user-rest (from the rest position) slot.
                let mut fa: crate::gc::HeldValues =
                    crate::gc::HeldValues::with_capacity(user_params.max(n));
                if has_synth || has_rest_flag {
                    for i in 0..n {
                        fa.push(crate::array::js_array_get_f64(arr, i as u32));
                    }
                    (fa, has_synth, has_rest_flag)
                } else {
                    for i in 0..user_params {
                        fa.push(if i < n {
                            crate::array::js_array_get_f64(arr, i as u32)
                        } else {
                            undef
                        });
                    }
                    (fa, false, false)
                }
            } else {
                // #5957: the signature HAS trailing `__perry_cap_*` params.
                // Pack the user args ourselves — rest-aware (a `constructor(
                // ...parts)` that ALSO captures combines a rest param with
                // trailing caps, which `call_vtable_method`'s own rest packing
                // would swallow) — then append exactly `sig_caps` snapshot
                // values. Call with synth/rest OFF since we packed the trailing
                // slot manually.
                let spread: crate::gc::HeldValues = (0..n)
                    .map(|i| crate::array::js_array_get_f64(arr, i as u32))
                    .collect();
                let mut fa =
                    constructor_user_arg_slots(cur, user_params, spread.as_ptr(), spread.len());
                for slot in 0..sig_caps as usize {
                    fa.push(caps.get(slot).map(|b| f64::from_bits(*b)).unwrap_or(undef));
                }
                (fa, false, false)
            };
            return call_vtable_method(
                ctor_ptr,
                this_raw,
                final_args.as_ptr(),
                final_args.len(),
                total_params,
                call_synth,
                call_rest,
            );
        }
        // A spread super call must initialize the same receiver as a direct
        // call. Only the terminal native constructor owns this initialization;
        // any registered user constructor above already ran and returned.
        if matches!(
            cur,
            crate::native_class_ids::EVENT_TARGET
                | crate::native_class_ids::ABORT_CONTROLLER
                | crate::native_class_ids::ABORT_SIGNAL
                | crate::native_class_ids::EVENT
                | crate::native_class_ids::CUSTOM_EVENT
                | crate::native_class_ids::DOM_EXCEPTION
        ) {
            let count = if arr.is_null() {
                0
            } else {
                crate::array::js_array_length(arr)
            };
            let arg = |i| {
                if i < count {
                    crate::array::js_array_get_f64(arr, i)
                } else {
                    undef
                }
            };
            match cur {
                crate::native_class_ids::EVENT_TARGET => {
                    crate::event_target_hook_slots::js_event_target_subclass_init(this_value, 0);
                }
                crate::native_class_ids::ABORT_CONTROLLER => {
                    crate::event_target_hook_slots::js_event_target_subclass_init(this_value, 1);
                }
                crate::native_class_ids::ABORT_SIGNAL => {
                    crate::event_target_hook_slots::js_event_target_subclass_init(this_value, 2);
                }
                crate::native_class_ids::EVENT | crate::native_class_ids::CUSTOM_EVENT => {
                    crate::event_target_hook_slots::js_event_subclass_init(
                        this_value,
                        arg(0),
                        arg(1),
                        count,
                        u32::from(cur == crate::native_class_ids::CUSTOM_EVENT),
                    );
                }
                _ => {
                    crate::event_target_hook_slots::js_dom_exception_subclass_init(
                        this_value,
                        arg(0),
                        arg(1),
                    );
                }
            }
            return undef;
        }
        let next = crate::object::get_parent_class_id(cur).unwrap_or(0);
        if next == cur {
            break;
        }
        cur = next;
        depth += 1;
    }
    // No registered Perry ancestor constructor. A `class X extends
    // Temporal.<Type>` heritage records its parent VALUE (the Temporal ctor
    // closure) at decl time but no class-id edge, so the walk above finds
    // nothing. Recover that value and, if it is a Temporal constructor, run it
    // and stash the returned cell as the subclass instance's brand — the
    // `super(...spread)` counterpart of the `js_fetch_or_value_super` branch
    // that handles non-spread `super(a, b)`. (#5587)
    {
        let parent_val = crate::object::class_registry::js_get_dynamic_parent_value(child_cid);
        if crate::object::global_this::temporal_ctor_kind(parent_val).is_some() {
            let this_box = crate::value::js_nanbox_pointer(this_raw);
            let n = if arr.is_null() {
                0
            } else {
                crate::array::js_array_length(arr)
            } as usize;
            let mut flat: crate::gc::HeldValues = crate::gc::HeldValues::with_capacity(n);
            for i in 0..n {
                flat.push(crate::array::js_array_get_f64(arr, i as u32));
            }
            crate::temporal::hooked::subclass_super(
                parent_val,
                this_box,
                flat.as_ptr(),
                flat.len(),
            );
        }
    }
    // `class X extends Intl.<Ctor>` via `super(...spread)`: the decl-time parent
    // value is the Intl constructor closure; run it (new.target set) and re-home
    // the branded instance onto `this`, the spread counterpart of the
    // `js_fetch_or_value_super` Intl branch.
    // `class X extends Intl.<Ctor>` — behind `intl-namespace` for the same
    // reason as the instanceof probe: with the feature off no Intl
    // constructor value exists, so the branch is unreachable, and skipping it
    // keeps this always-live path from pinning the Intl constructor web.
    {
        let parent_val = crate::object::class_registry::js_get_dynamic_parent_value(child_cid);
        if crate::intl::hooked::is_intl_constructor_value(parent_val) {
            let this_box = crate::value::js_nanbox_pointer(this_raw);
            let n = if arr.is_null() {
                0
            } else {
                crate::array::js_array_length(arr)
            } as usize;
            let mut flat: crate::gc::HeldValues = crate::gc::HeldValues::with_capacity(n);
            for i in 0..n {
                flat.push(crate::array::js_array_get_f64(arr, i as u32));
            }
            crate::intl::hooked::intl_subclass_super(
                parent_val,
                this_box,
                flat.as_ptr(),
                flat.len(),
            );
        }
    }
    undef
}

/// Keepalive anchor (generated-code-only callee).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_SUPER_CONSTRUCT_APPLY: unsafe extern "C-unwind" fn(u32, f64, f64) -> f64 =
    js_super_construct_apply;

/// Call `super.method(...)` through the same property lookup as `super.method`.
/// The home prototype's actual parent edge and the original receiver govern
/// native bases, repeated class evaluations, accessors and prototype changes.
///
/// # Safety
/// `name_ptr` must be valid for `name_len` bytes; `args_ptr` for `args_len`
/// `f64`s (or null when `args_len == 0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_super_method_call_dynamic(
    child_class_id: u32,
    name_ptr: *const u8,
    name_len: usize,
    this_value: f64,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    if child_class_id == 0 || name_ptr.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let Ok(name) = std::str::from_utf8(std::slice::from_raw_parts(name_ptr, name_len)) else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    // Legacy ABI takes bytes. Protect values across its key allocation;
    // generated callers pass their interned key to the shared operation.
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this_value);
    let args = if args_ptr.is_null() || args_len == 0 {
        crate::gc::RootedSlice::new()
    } else {
        scope.root_nanbox_f64_slice(std::slice::from_raw_parts(args_ptr, args_len))
    };
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let key = crate::value::nanbox_string_key(key);
    let args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
    js_super_method_call_key(
        child_class_id,
        key,
        receiver.get_nanbox_f64(),
        args.as_ptr(),
        args.len(),
    )
}

/// Call super with codegen's interned property key, without allocating a
/// new string for each invocation.
///
/// # Safety
/// args_ptr holds args_len values, or is null for zero arguments.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_super_method_call_key(
    child_class_id: u32,
    key: f64,
    this_value: f64,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    super::class_super_chain::super_call_with_lookup(
        key,
        this_value,
        args_ptr,
        args_len,
        |key, receiver| {
            Some(crate::value::JSValue::from_bits(
                super::js_super_accessor_get(child_class_id, key, receiver).to_bits(),
            ))
        },
    )
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_SUPER_METHOD_CALL_KEY: unsafe extern "C" fn(
    u32,
    f64,
    f64,
    *const f64,
    usize,
) -> f64 = js_super_method_call_key;

/// Keepalive anchor (generated-code-only callee).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_SUPER_METHOD_CALL_DYNAMIC: unsafe extern "C" fn(
    u32,
    *const u8,
    usize,
    f64,
    *const f64,
    usize,
) -> f64 = js_super_method_call_dynamic;

/// `super.method(...spread)` dispatch where the argument count is dynamic.
/// Codegen flattens every argument (regular args plus every spread-expanded
/// element) into a single JS array `args_array`, then routes here. We
/// materialise that array into a contiguous flat `f64` buffer and forward to
/// `js_super_method_call_dynamic`, so a `super.emit(event, ...args)` forwarding
/// a rest param to a native base (EventEmitter) delivers the spread elements as
/// individual arguments instead of one array. Without this the plain
/// `SuperMethodCall` lowering passed the spread operand as ONE positional arg.
///
/// # Safety
/// `name_ptr` must be valid for `name_len` bytes. `args_array` is a NaN-boxed
/// array pointer (or any non-array value, treated as zero args).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_super_method_call_dynamic_apply(
    child_class_id: u32,
    name_ptr: *const u8,
    name_len: usize,
    this_value: f64,
    args_array: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this_value);
    let args = scope.root_nanbox_f64(args_array);
    let key = crate::string::js_string_from_bytes(name_ptr, name_len as u32);
    js_super_method_call_key_apply(
        child_class_id,
        crate::value::nanbox_string_key(key),
        receiver.get_nanbox_f64(),
        args.get_nanbox_f64(),
    )
}

/// Spread calls use the same interned key and value-call operation.
///
/// # Safety
/// args_array is a NaN-boxed array value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_super_method_call_key_apply(
    child_class_id: u32,
    key: f64,
    this_value: f64,
    args_array: f64,
) -> f64 {
    let arr =
        (args_array.to_bits() & crate::value::POINTER_MASK) as *const crate::array::ArrayHeader;
    let n = if arr.is_null() {
        0usize
    } else {
        crate::array::js_array_length(arr) as usize
    };
    let mut flat: crate::gc::HeldValues = crate::gc::HeldValues::with_capacity(n);
    for i in 0..n {
        flat.push(crate::array::js_array_get_f64(arr, i as u32));
    }
    let (args_ptr, args_len) = if flat.is_empty() {
        (std::ptr::null(), 0usize)
    } else {
        (flat.as_ptr(), flat.len())
    };
    js_super_method_call_key(child_class_id, key, this_value, args_ptr, args_len)
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_SUPER_METHOD_CALL_KEY_APPLY: unsafe extern "C" fn(u32, f64, f64, f64) -> f64 =
    js_super_method_call_key_apply;

/// Keepalive anchor (generated-code-only callee).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_SUPER_METHOD_CALL_DYNAMIC_APPLY: unsafe extern "C" fn(
    u32,
    *const u8,
    usize,
    f64,
    f64,
) -> f64 = js_super_method_call_dynamic_apply;

/// Run the constructor of class `parent_cid` (or its nearest ctor-bearing
/// ancestor) on the EXISTING `this`, taking arguments from a flat f64 buffer —
/// the codegen `super()` ABI. Returns `true` when a constructor was found and
/// invoked.
///
/// Used by `js_fetch_or_value_super` for the `class X extends _mod.default`
/// case where the dynamic parent value resolves to a ClassRef (a real
/// registered Perry class — Next.js `NextNodeServer extends base-server`'s
/// default `Server`). A ClassRef is NaN-tagged, so it is NOT callable via
/// `js_native_call_value` (that path early-returns `undefined`); the base
/// constructor would never run and parent `this.<field> = …` writes would be
/// lost. This invokes the class constructor directly, mirroring
/// `js_super_construct_apply` but starting from `parent_cid` inclusive and
/// reading a flat arg buffer instead of an array handle.
///
/// # Safety
/// `this_raw` must be a valid `ObjectHeader` pointer (as `i64`); `args_ptr`
/// must point to `args_len` valid `f64`s (or be null when `args_len == 0`).
/// Return the constructor result so a super caller can adopt a replacement
/// receiver; return undefined when no constructor was found.
pub(crate) unsafe fn run_class_constructor_on_this_flat(
    parent_cid: u32,
    this_raw: i64,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    if this_raw == 0 || parent_cid == 0 {
        return undef;
    }
    if let Some(value) = super::default_derived_constructor::try_construct(
        parent_cid,
        None,
        crate::value::js_nanbox_pointer(this_raw),
        args_ptr,
        args_len,
    ) {
        return value;
    }
    // The constructor run here is the class value's own, not an evaluation's:
    // a derived evaluation of the same template replaying above must not
    // answer for its `super()`.
    let _active_evaluation = super::class_registry::push_active_class_evaluation(undef);
    let mut cur = parent_cid;
    let mut depth = 0usize;
    while cur != 0 && depth < 64 {
        if let Some((ctor_ptr, total_params, sig_caps)) = lookup_class_constructor(cur) {
            if sig_caps == 0 && lookup_class_constructor_flags(cur) == (false, false, None) {
                return call_vtable_method(
                    ctor_ptr,
                    this_raw,
                    args_ptr,
                    args_len,
                    total_params,
                    false,
                    false,
                );
            }
            // #5957: signature-truth user/cap split + rest-aware packing (see
            // `js_super_construct_apply`). This flat dispatcher is the one the
            // dynamic-parent super leg reaches (`js_fetch_or_value_super` →
            // ClassRef fallback), so the capless-sig-with-snapshot mixin case
            // resolves here: sig_caps == 0 ⇒ user_params == total_params ⇒ the
            // forwarded user args survive.
            let caps = class_capture_values(cur).unwrap_or_default();
            let user_params = (total_params as usize).saturating_sub(sig_caps as usize);
            let mut final_args = constructor_user_arg_slots(cur, user_params, args_ptr, args_len);
            for slot in 0..sig_caps as usize {
                final_args.push(caps.get(slot).map(|b| f64::from_bits(*b)).unwrap_or(undef));
            }
            return call_vtable_method(
                ctor_ptr,
                this_raw,
                final_args.as_ptr(),
                final_args.len(),
                total_params,
                false,
                false,
            );
        }
        let next = crate::object::get_parent_class_id(cur).unwrap_or(0);
        if next == cur {
            break;
        }
        cur = next;
        depth += 1;
    }
    undef
}

/// #1787: replay a class expression's constructor on a freshly-allocated
/// instance. `classobj_value` is the NaN-boxed heap class object the `new`
/// callee resolved to; `class_cid` is its (template) class_id; `inst` is the
/// already-allocated instance; `args_ptr`/`args_len` are the `new`-call args.
///
/// The constructor's parameters are `[user params..., capture params...]`. The
/// `new`-call args fill the user slots; the per-evaluation captures
/// snapshotted onto the class object (`__perry_ctor_caps`, an own array in
/// capture-param order) fill the trailing slots. No-op when the class has no
/// registered constructor.
/// #6469: spec default Error-init for a dynamic `new` whose entire ctor chain
/// is implicit and terminates at the native Error base. The static-`new` path
/// synthesizes this at codegen (#573, `lower_call/new.rs`: forward args[0]
/// into `this.message`); the two dynamic replay paths below used to bail with
/// a silent `return`, so `new <classValue>("msg")` on any bare
/// `class X extends Error {}` produced a message-less instance. effect's
/// `makeException` classes are exactly this shape and are ONLY constructed
/// dynamically (the class escapes its factory), so every effect error printed
/// "An error has occurred". Mirrors the static arm: ToString(args[0]) → own
/// `message` when present and not undefined. `name` / `instanceof` /
/// `toString` already resolve through `extends_builtin_error` elsewhere.
unsafe fn default_error_init_for_implicit_chain(
    class_cid: u32,
    inst: *mut ObjectHeader,
    args_ptr: *const f64,
    args_len: usize,
) {
    if !crate::object::extends_builtin_error(class_cid) {
        return;
    }
    let arg = |index| {
        if args_ptr.is_null() || index >= args_len {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        } else {
            *args_ptr.add(index)
        }
    };
    js_error_subclass_default_init_with_options(
        crate::value::js_nanbox_pointer(inst as i64),
        arg(0),
        arg(1),
    );
}

/// #6469: spec default Error-init, called from the SYNTHESIZED standalone
/// constructor of a no-own-ctor class whose ancestor walk terminates at a
/// native Error-family base (`class X extends Error {}` — effect's
/// `makeException` shape). The static-`new` path bakes this init at the call
/// site (#573, `lower_call/new.rs`); the standalone ctor — the only body the
/// DYNAMIC construct replay runs — must init the Error fields too.
///
/// `message` follows the spec's "If message is not undefined" guard: the
/// standalone ctor's forwarding params are padded with undefined for missing
/// call args, and setting an OWN undefined `message` would shadow
/// `Error.prototype.message` (""). Set non-enumerable, matching the built-in
/// (test262 NativeError/*-message). `name` remains inherited from the
/// terminating Error-family prototype (#9440).
///
/// # Safety
/// `this_val` and `msg` must be live JavaScript values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_error_subclass_default_init(this_val: f64, msg: f64) {
    let bits = this_val.to_bits();
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    if raw < 0x10000 {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_h = scope.root_nanbox_f64(this_val);
    let msg_h = scope.root_nanbox_f64(msg);
    // Capture first: V8 exposes `stack` before `message` from
    // `getOwnPropertyNames`, and the lazy getter still observes the later
    // message or an explicit user-assigned `name`.
    crate::error::js_error_subclass_capture_stack(this_h.get_nanbox_f64());
    let msg = msg_h.get_nanbox_f64();
    if msg.to_bits() != crate::value::TAG_UNDEFINED {
        let msg_str = crate::value::js_jsvalue_to_string(msg);
        if !msg_str.is_null() {
            let msg_str_h = scope.root_string_ptr(msg_str);
            let key_h = scope.root_string_ptr(crate::string::js_string_from_bytes(
                b"message".as_ptr(),
                b"message".len() as u32,
            ));
            let inst =
                crate::value::js_nanbox_get_pointer(this_h.get_nanbox_f64()) as *mut ObjectHeader;
            msg_str_h.with_const_ptr::<crate::StringHeader, _>(|msg_str| {
                let boxed = f64::from_bits(
                    crate::value::STRING_TAG | (msg_str as u64 & crate::value::POINTER_MASK),
                );
                key_h.with_const_ptr::<crate::StringHeader, _>(|key| {
                    crate::object::js_object_set_field_by_name_nonenum(inst, key, boxed);
                });
            });
        }
    }
}

/// Default Error forwarding must preserve the options argument even when
/// message is undefined (effect's YieldableError -> Data.Error chain).
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_error_subclass_default_init_with_options(
    this_val: f64,
    msg: f64,
    options: f64,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_h = scope.root_nanbox_f64(this_val);
    let options_h = scope.root_nanbox_f64(options);
    js_error_subclass_default_init(this_val, msg);
    let inst = crate::value::js_nanbox_get_pointer(this_h.get_nanbox_f64()) as *mut ObjectHeader;
    crate::error::js_error_apply_cause_to_object(inst, options_h.get_nanbox_f64());
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ERROR_SUBCLASS_DEFAULT_INIT_WITH_OPTIONS: unsafe extern "C" fn(f64, f64, f64) =
    js_error_subclass_default_init_with_options;

/// Keepalive: generated code is the only caller (#6469).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ERROR_SUBCLASS_DEFAULT_INIT: unsafe extern "C" fn(f64, f64) =
    js_error_subclass_default_init;

/// Find the per-evaluation class object that owns `target_cid` while walking a
/// fresh derived class's pinned parent chain. The template class-id registry
/// identifies which constructor to replay, but it cannot identify which
/// evaluation's captured environment belongs to that constructor.
pub(crate) fn pinned_class_object_for_ancestor(start: f64, target_cid: u32) -> Option<f64> {
    let mut current = start;
    let mut depth = 0usize;
    while depth < 32 && super::class_registry::is_class_object_value(current) {
        let object =
            crate::value::JSValue::from_bits(current.to_bits()).as_pointer::<ObjectHeader>();
        if object.is_null() {
            return None;
        }
        if crate::object::object_member_class_id(object) == target_cid {
            return Some(current);
        }
        current = super::class_registry::class_object_pinned_parent(object)?;
        depth += 1;
    }
    None
}

pub(crate) unsafe fn replay_class_object_constructor(
    classobj_value: f64,
    class_cid: u32,
    inst: *mut ObjectHeader,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    replay_class_object_constructor_impl(
        classobj_value,
        class_cid,
        inst,
        ReplayArgs { args_ptr, args_len },
        true,
        None,
        None,
    )
}

unsafe fn replay_class_object_super_constructor(
    classobj_value: f64,
    class_cid: u32,
    inst: *mut ObjectHeader,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    replay_class_object_constructor_impl(
        classobj_value,
        class_cid,
        inst,
        ReplayArgs { args_ptr, args_len },
        false,
        None,
        None,
    )
}

/// A construct site already resolved this evaluation's own compiled entry.
pub(crate) unsafe fn construct_class_object_resolved(
    classobj_value: f64,
    class_cid: u32,
    inst: *mut ObjectHeader,
    args_ptr: *const f64,
    args_len: usize,
    entry: Option<(usize, u32, u32)>,
    capture_slot: Option<(u32, u32)>,
) -> f64 {
    if let Some(value) = super::default_derived_constructor::try_construct(
        class_cid,
        Some(classobj_value),
        crate::value::js_nanbox_pointer(inst as i64),
        args_ptr,
        args_len,
    ) {
        return value;
    }
    // The construction boundary owns roots for this exact evaluation and
    // receiver, and has installed its heritage pin and private brand. A
    // validated own entry needs no replay setup or duplicate brand lookup.
    if let Some((ctor_ptr, total_params, 0)) = entry
        && lookup_class_constructor_flags(class_cid) == (false, false, None)
    {
        return call_class_object_constructor_entry(
            classobj_value,
            inst,
            args_ptr,
            args_len,
            ctor_ptr,
            total_params,
        );
    }
    if let (Some(entry), Some(capture_slot)) = (entry, capture_slot)
        && lookup_class_constructor_flags(class_cid) == (false, false, None)
        && let Some(result) = call_class_object_captured_entry(
            classobj_value,
            class_cid,
            inst,
            args_ptr,
            args_len,
            entry,
            capture_slot,
        )
    {
        return result;
    }
    replay_class_object_constructor_impl(
        classobj_value,
        class_cid,
        inst,
        ReplayArgs { args_ptr, args_len },
        false,
        entry,
        capture_slot,
    )
}

/// The argument vector of the construction.
struct ReplayArgs {
    args_ptr: *const f64,
    args_len: usize,
}

unsafe fn replay_class_object_constructor_impl(
    classobj_value: f64,
    class_cid: u32,
    inst: *mut ObjectHeader,
    ReplayArgs { args_ptr, args_len }: ReplayArgs,
    pin_constructing_class: bool,
    entry: Option<(usize, u32, u32)>,
    capture_slot: Option<(u32, u32)>,
) -> f64 {
    // Callers scope their argument read with `with_mut_ptr`; establish this
    // function's own roots before any constructor-replay path can allocate.
    let scope = crate::gc::RuntimeHandleScope::new();
    let classobj_handle = scope.root_nanbox_f64(classobj_value);
    let inst_handle = scope.root_raw_mut_ptr(inst);
    // #10624: remember which specific evaluation of this template built
    // `inst`, so a later `instanceof` check against it can walk THAT
    // evaluation's own pinned heritage instead of the shared, possibly
    // since-overwritten class_id registry (`object/instanceof.rs`'s
    // `class_chain_reaches_dynamic`). Runs before anything below can
    // allocate/collect and return early, so `inst` is pinned regardless of
    // which path this replay takes.
    if pin_constructing_class {
        inst_handle.with_mut_ptr::<ObjectHeader, _>(|inst| {
            super::class_registry::pin_instance_constructing_class(
                inst,
                classobj_handle.get_nanbox_f64(),
            );
        });
    }
    // A receiver allocated by a STATICALLY declared subclass
    // (`class Sub extends mixin(Base) {}`) carries no evaluation brand: only
    // the `new <class value>` path stamps one. Running this evaluation's
    // constructor on it without one left every private field the
    // constructor declares unreachable, so `this.#x = v` threw "Cannot write
    // private member #x to an object whose class did not declare it"
    // (@npmcli/arborist's mixins). Brand it with this evaluation, the most
    // derived one it has; a receiver already branded by a more-derived
    // evaluation keeps that brand, whose pinned heritage reaches this one.
    inst_handle.with_mut_ptr::<ObjectHeader, _>(|inst| {
        let value = crate::value::js_nanbox_pointer(inst as i64);
        if super::field_get_set::private_evaluation_brand_value(value).is_none() {
            super::field_get_set::stamp_private_birth_evaluation_brand(
                inst,
                classobj_handle.get_nanbox_f64(),
            );
        }
    });
    // A `super(...)` into a class without a constructor: its compiled body takes
    // a fixed number of parameters, so a parent that counts its arguments
    // (`Array`) would not see how many were passed.
    if let Some(value) = inst_handle.with_mut_ptr::<ObjectHeader, _>(|inst| {
        super::default_derived_constructor::try_construct(
            class_cid,
            Some(classobj_handle.get_nanbox_f64()),
            crate::value::js_nanbox_pointer(inst as i64),
            args_ptr,
            args_len,
        )
    }) {
        return value;
    }
    // Spec: a derived class with no own `constructor` gets the implicit
    // `constructor(...args) { super(...args) }` — the nearest ancestor's ctor
    // must run with the same argument list. `lookup_class_constructor` holds
    // OWN ctors only, so walk the parent chain (static edges and the
    // dynamically-registered `class X extends <runtime value>` edges both
    // live in CLASS_REGISTRY). Bailing out here instead constructed a
    // FIELD-LESS instance silently — mysql2's promise mixin
    // (`module.exports = class extends Pool { promise() {…} }`) produced a
    // Pool whose ctor never ran, so `pool.config` was undefined and Next.js
    // requests died far from the fault (myairank wall 7).
    let mut ctor_cid = class_cid;
    let mut depth = 0usize;
    let found = loop {
        if let Some(found) = entry
            .filter(|_| ctor_cid == class_cid)
            .or_else(|| lookup_class_constructor(ctor_cid))
        {
            break Some(found);
        }
        match super::class_registry::get_parent_class_id(ctor_cid) {
            Some(p) if p != 0 && p != ctor_cid && depth < 32 => {
                ctor_cid = p;
                depth += 1;
            }
            _ => break None,
        }
    };
    let Some((ctor_ptr, total_params, sig_caps)) = found else {
        // #6469: all-implicit ctor chain to a native base — run the spec
        // default Error-init instead of silently constructing message-less.
        inst_handle.with_mut_ptr::<ObjectHeader, _>(|inst| {
            default_error_init_for_implicit_chain(class_cid, inst, args_ptr, args_len);
        });
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };

    if ctor_cid == class_cid
        && sig_caps == 0
        && lookup_class_constructor_flags(ctor_cid) == (false, false, None)
    {
        return inst_handle.with_mut_ptr::<ObjectHeader, _>(|inst| {
            call_class_object_constructor_entry(
                classobj_handle.get_nanbox_f64(),
                inst,
                args_ptr,
                args_len,
                ctor_ptr,
                total_params,
            )
        });
    }

    if ctor_cid == class_cid
        && lookup_class_constructor_flags(ctor_cid) == (false, false, None)
        && let Some(capture_slot) = capture_slot
        && let Some(result) = inst_handle.with_mut_ptr::<ObjectHeader, _>(|inst| {
            call_class_object_captured_entry(
                classobj_handle.get_nanbox_f64(),
                class_cid,
                inst,
                args_ptr,
                args_len,
                (ctor_ptr, total_params, sig_caps),
                capture_slot,
            )
        })
    {
        return result;
    }

    // Read the snapshotted captures (an own array, in capture-param order).
    // When the implicit derived constructor walk resolves an ancestor, follow
    // THIS class object's pinned per-evaluation parent chain and take the
    // capture array from the matching ancestor object. Falling straight back
    // to the template-wide declaration snapshot loses a fresh parent's
    // environment (`class extends makeParent(tag) {}`), so inherited methods
    // read `undefined` even though the instance's prototype chain is correct.
    let capture_owner = if ctor_cid == class_cid {
        classobj_handle.get_nanbox_f64()
    } else {
        pinned_class_object_for_ancestor(classobj_handle.get_nanbox_f64(), ctor_cid)
            .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED))
    };
    let capture_owner_handle = scope.root_nanbox_f64(capture_owner);
    let caps_val =
        if super::class_registry::is_class_object_value(capture_owner_handle.get_nanbox_f64()) {
            crate::object::js_object_get_own_field_or_undef(
                capture_owner_handle.get_nanbox_f64(),
                b"__perry_ctor_caps".as_ptr(),
                17,
            )
        } else {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        };
    let caps_jv = crate::value::JSValue::from_bits(caps_val.to_bits());
    let caps_arr_handle = if caps_jv.is_pointer() {
        let arr = caps_jv.as_pointer::<crate::array::ArrayHeader>();
        if arr.is_null() {
            None
        } else {
            Some(scope.root_raw_const_ptr(arr))
        }
    } else {
        None
    };
    let n_caps = caps_arr_handle.as_ref().map_or(0, |handle| {
        handle.with_const_ptr::<crate::array::ArrayHeader, _>(|arr| {
            crate::array::js_array_length(arr)
        })
    });

    // A class DECLARATION reached as a heap class object (webpack interop:
    // `t["default"] = PQueue` read back cross-module) has no per-evaluation
    // `__perry_ctor_caps` array — fall back to the decl-site snapshot
    // (CLASS_CAPTURE_VALUES), exactly like the ClassRef replay path. Without
    // this, the trailing `__perry_cap_*` ctor params read the USER args
    // (p-queue's `new PQueue({...})` left `i.default` undefined and
    // `new e.queueClass` threw "undefined is not a constructor").
    let snapshot_caps: Vec<u64> = if n_caps == 0 {
        // Keyed by the ctor's OWNING class (`ctor_cid` — differs from
        // `class_cid` when the parent walk resolved an ancestor's ctor).
        class_capture_values(ctor_cid).unwrap_or_default()
    } else {
        Vec::new()
    };
    // #5957: user/cap split from the SIGNATURE cap count (not the per-eval /
    // snapshot length — a dynamic-parent ctor is capless while a snapshot
    // exists, and the old `max(per-eval, snapshot)` subtraction ate user args).
    let user_params = (total_params as usize).saturating_sub(sig_caps as usize);
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    // #wall3: a `constructor(...args)` (rest param) called via the dynamic
    // member-new path (`new ns.Sub(opts)` → js_new_function_construct →
    // is_class_object_value → here) must BUNDLE the trailing call args into a JS
    // array for the rest slot. call_vtable_method's own `has_rest` can't do it
    // because the rest param is NOT last here — the positional `__perry_cap_*`
    // capture params follow it — so the trailing arrays are packed before the
    // caps are appended. Without this the rest binds to the first arg as a
    // scalar (`args`=opts, not [opts]) and `super(...args)` spreads a bare object
    // → 0x400000000 mis-box → crash (Next.js `new c.AppPageRouteModule({...})`).
    let mut final_args = constructor_user_arg_slots(ctor_cid, user_params, args_ptr, args_len);
    // Exactly `sig_caps` trailing cap slots: per-evaluation snapshot first
    // (class EXPRESSIONS carry `__perry_ctor_caps`), decl-site snapshot second
    // (class DECLARATIONS reached as heap values), undefined last.
    for slot in 0..sig_caps as usize {
        let v = if (slot as u32) < n_caps {
            caps_arr_handle
                .as_ref()
                .expect("non-empty capture array should have a runtime handle")
                .with_const_ptr::<crate::array::ArrayHeader, _>(|caps_arr| {
                    crate::array::js_array_get_f64(caps_arr, slot as u32)
                })
        } else if let Some(bits) = snapshot_caps.get(slot) {
            f64::from_bits(*bits)
        } else {
            undef
        };
        final_args.push(v);
    }
    // #9364: name the evaluation this constructor belongs to for the duration
    // of the replay, so a `super()` in its body resolves THIS class object's
    // pinned heritage rather than the template's last-wins stash. `capture_owner`
    // is the class object that owns `ctor_ptr` — the same object whose captured
    // environment fills the trailing cap params — so it is also the object whose
    // heritage that constructor's `super()` means.
    let _active_evaluation =
        super::class_registry::push_active_class_evaluation(capture_owner_handle.get_nanbox_f64());
    inst_handle.with_mut_ptr::<ObjectHeader, _>(|inst| {
        super::class_registry::call_vtable_method_with_private_brand(
            ctor_ptr,
            inst as i64,
            final_args.as_ptr(),
            final_args.len(),
            MethodParams {
                param_count: total_params,
                has_synthetic_arguments: false,
                // Capture-forwarding constructor args are materialized positionally
                // above (including any caps), so no trailing rest re-packing here.
                has_rest: false,
            },
            capture_owner_handle.get_nanbox_f64(),
        )
    })
}

/// Replay a registered class declaration constructor for an INT32-tagged
/// ClassRef callee. Unlike class-expression values, class declarations do not
/// carry per-evaluation capture slots on a heap class object, so only the
/// user-provided `new` arguments are forwarded.
pub(crate) unsafe fn construct_registered_class_resolved(
    class_cid: u32,
    inst: *mut ObjectHeader,
    args_ptr: *const f64,
    args_len: usize,
    entry: Option<(usize, u32, u32)>,
) -> f64 {
    if let Some(value) = super::default_derived_constructor::try_construct(
        class_cid,
        None,
        crate::value::js_nanbox_pointer(inst as i64),
        args_ptr,
        args_len,
    ) {
        return value;
    }
    // This constructor is the class value's own: an evaluation of the same
    // template that constructs it must not answer for its `super`. Without one
    // there is no guard, so the constructor is a tail call and a throw has one
    // frame less to walk.
    if super::class_registry::class_evaluation_is_active() {
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        let _hidden = super::class_registry::push_active_class_evaluation(undefined);
        return construct_registered_class_resolved(class_cid, inst, args_ptr, args_len, entry);
    }
    // Spec: a derived class with no own `constructor` gets the implicit
    // `constructor(...args) { super(...args) }` — the nearest ancestor's ctor
    // runs with the same argument list. `lookup_class_constructor` holds OWN
    // ctors only, so walk the parent chain (static edges and the
    // dynamically-registered `class X extends <runtime value>` edges both
    // live in CLASS_REGISTRY). Bailing out here instead constructed a
    // FIELD-LESS instance silently — mysql2's promise mixin
    // (`module.exports = class extends Pool { promise() {…} }`) produced a
    // Pool whose ctor never ran, and the first `.config` read blew up far
    // from the fault.
    let mut ctor_cid = class_cid;
    let mut depth = 0usize;
    let found = loop {
        if let Some(found) = entry
            .filter(|_| ctor_cid == class_cid)
            .or_else(|| lookup_class_constructor(ctor_cid))
        {
            break Some(found);
        }
        match super::class_registry::get_parent_class_id(ctor_cid) {
            Some(p) if p != 0 && p != ctor_cid && depth < 32 => {
                ctor_cid = p;
                depth += 1;
            }
            _ => break None,
        }
    };
    let Some((ctor_ptr, total_params, sig_caps)) = found else {
        // #6469: all-implicit ctor chain to a native base — run the spec
        // default Error-init instead of silently constructing message-less.
        default_error_init_for_implicit_chain(class_cid, inst, args_ptr, args_len);
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };

    if sig_caps == 0 && lookup_class_constructor_flags(ctor_cid) == (false, false, None) {
        return call_vtable_method(
            ctor_ptr,
            inst as i64,
            args_ptr,
            args_len,
            total_params,
            false,
            false,
        );
    }

    // A function-nested class declaration may carry a decl-site capture
    // snapshot (see CLASS_CAPTURE_VALUES). The ctor's trailing
    // `__perry_cap_<id>` params are filled from it; user args fill the rest.
    // #5957: the split is the SIGNATURE cap count, not the snapshot length.
    // Keyed by the ctor's OWNING class (`ctor_cid`), which differs from
    // `class_cid` when the walk above resolved an ancestor's ctor.
    let caps = class_capture_values(ctor_cid).unwrap_or_default();
    let user_params = (total_params as usize).saturating_sub(sig_caps as usize);

    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    // #wall3: a `constructor(...args)` reached via the dynamic class-REF member-new
    // path (`new ns.Sub(opts)` where ns.Sub resolves to an INT32 ClassRef at
    // runtime → js_new_function_construct → constructor_class_ref_id →
    // construct_registered_class_ref → here) must BUNDLE trailing call args into a
    // JS array for the rest slot. The rest is NOT the last ctor param (positional
    // `__perry_cap_*` capture params follow it), so call_vtable_method's own
    // `has_rest` can't pack it — the trailing arrays are packed before the caps
    // are appended. Without this the rest binds to the first arg as a
    // scalar (`args`=opts, not [opts]) and `super(...args)` spreads a bare object
    // → 0x400000000 mis-box → crash (Next.js `new c.AppPageRouteModule({...})`).
    let mut final_args = constructor_user_arg_slots(ctor_cid, user_params, args_ptr, args_len);
    for slot in 0..sig_caps as usize {
        final_args.push(caps.get(slot).map(|b| f64::from_bits(*b)).unwrap_or(undef));
    }
    call_vtable_method(
        ctor_ptr,
        inst as i64,
        final_args.as_ptr(),
        final_args.len(),
        total_params,
        false,
        false,
    )
}

#[cfg(test)]
mod construct_entry_tests {
    use super::*;

    extern "C" fn root_count(_: f64) -> f64 {
        crate::gc::RuntimeHandleScope::active_len_for_tests() as f64
    }

    extern "C" fn sees_an_evaluation(_: f64) -> f64 {
        let active =
            super::super::class_registry::evaluation_heritage::active_class_evaluation_value(
                0x6f25,
            );
        f64::from(u8::from(active.is_some()))
    }

    /// A later evaluation whose constructor constructs the class of the first
    /// one does not answer for it.
    #[test]
    fn a_class_constructed_by_id_hides_the_evaluation_around_it() {
        unsafe {
            let cid = 0x6f25;
            let code = sees_an_evaluation as *const () as usize;
            js_register_class_constructor(cid as i64, code as i64, 0, 0);
            let scope = crate::gc::RuntimeHandleScope::new();
            let class = scope.root_raw_mut_ptr(crate::object::js_object_alloc(cid, 0));
            let instance = scope.root_raw_mut_ptr(crate::object::js_object_alloc(cid, 0));
            class.with_mut_ptr::<ObjectHeader, _>(|p| {
                crate::object::class_registry::js_object_mark_class(p as i64)
            });
            let outer = class
                .with_mut_ptr::<ObjectHeader, _>(|p| crate::value::js_nanbox_pointer(p as i64));
            let _outer = super::super::class_registry::push_active_class_evaluation(outer);
            assert_eq!(
                sees_an_evaluation(0.0),
                1.0,
                "fixture: the outer one is active"
            );
            let seen = instance.with_mut_ptr::<ObjectHeader, _>(|p| {
                construct_registered_class_resolved(cid, p, std::ptr::null(), 0, None)
            });
            assert_eq!(seen, 0.0);
        }
    }

    #[test]
    fn capless_entry_does_not_open_a_replay_frame() {
        unsafe {
            let cid = 0x6f24;
            let code = root_count as *const () as usize;
            js_register_class_constructor(cid as i64, code as i64, 0, 0);
            let scope = crate::gc::RuntimeHandleScope::new();
            let class = scope.root_raw_mut_ptr(crate::object::js_object_alloc(cid, 0));
            let instance = scope.root_raw_mut_ptr(crate::object::js_object_alloc(cid, 0));
            let class_value = class
                .with_mut_ptr::<ObjectHeader, _>(|p| crate::value::js_nanbox_pointer(p as i64));
            let expected = instance.with_mut_ptr::<ObjectHeader, _>(|p| {
                call_class_object_constructor_entry(class_value, p, std::ptr::null(), 0, code, 0)
            });
            let actual = instance.with_mut_ptr::<ObjectHeader, _>(|p| {
                construct_class_object_resolved(
                    class_value,
                    cid,
                    p,
                    std::ptr::null(),
                    0,
                    Some((code, 0, 0)),
                    None,
                )
            });
            assert_eq!(
                actual, expected,
                "a validated own entry must bypass replay setup"
            );
        }
    }
}

#[cfg(test)]
mod constructor_arg_slot_tests {
    use super::*;

    /// A distinct class id per case: `CLASS_CONSTRUCTOR_FLAGS` is
    /// process-global.
    fn key(case: u32) -> u32 {
        10_484_000 + case
    }

    fn array_of(value: f64) -> (usize, u32) {
        let arr = crate::value::js_nanbox_get_pointer(value) as *const crate::array::ArrayHeader;
        assert!(!arr.is_null(), "expected a packed array, got {value}");
        let len = crate::array::js_array_length(arr);
        (arr as usize, len)
    }

    fn element(value: f64, index: u32) -> f64 {
        let arr = crate::value::js_nanbox_get_pointer(value) as *const crate::array::ArrayHeader;
        crate::array::js_array_get_f64(arr, index)
    }

    #[test]
    fn the_synthesized_arguments_slot_takes_every_argument() {
        let cid = key(1);
        // `constructor(p, q)` reading `arguments`: two fixed slots, then the
        // synthesized array at index 2.
        js_register_class_constructor_flags(cid as i64, 1, 0, 2);

        let args = [11.0, 22.0, 33.0];
        let slots = unsafe { constructor_user_arg_slots(cid, 3, args.as_ptr(), args.len()) };
        assert_eq!(slots.len(), 3);
        assert_eq!(slots[0], 11.0);
        assert_eq!(slots[1], 22.0);
        let (arr, len) = array_of(slots[2]);
        assert_eq!(len, 3, "`arguments` must hold every supplied argument");
        assert_eq!(element(slots[2], 2), 33.0);
        assert!(
            unsafe {
                crate::array::array_has_arguments_object_flag(
                    arr as *const crate::array::ArrayHeader,
                )
            },
            "the packed array must be marked as an Arguments object"
        );

        // Fewer arguments than declared parameters: the fixed slots pad with
        // `undefined` while `arguments.length` stays at what was passed.
        let one = [11.0];
        let slots = unsafe { constructor_user_arg_slots(cid, 3, one.as_ptr(), one.len()) };
        assert_eq!(slots[1].to_bits(), crate::value::TAG_UNDEFINED);
        assert_eq!(array_of(slots[2]).1, 1);

        let slots = unsafe { constructor_user_arg_slots(cid, 3, std::ptr::null(), 0) };
        assert_eq!(array_of(slots[2]).1, 0);
    }

    #[test]
    fn a_user_rest_and_arguments_constructor_fills_both_arrays() {
        let cid = key(2);
        // `constructor(first, ...rest)` reading `arguments`: one fixed slot,
        // the rest array at index 1, the full argument list at index 2.
        js_register_class_constructor_flags(cid as i64, 1, 1, 1);

        let args = [11.0, 22.0, 33.0];
        let slots = unsafe { constructor_user_arg_slots(cid, 3, args.as_ptr(), args.len()) };
        assert_eq!(slots.len(), 3);
        assert_eq!(slots[0], 11.0);
        assert_eq!(array_of(slots[1]).1, 2, "rest holds the tail only");
        assert_eq!(element(slots[1], 0), 22.0);
        assert_eq!(array_of(slots[2]).1, 3, "`arguments` holds all three");
    }

    #[test]
    fn an_unflagged_rest_constructor_keeps_tail_only_packing() {
        let cid = key(3);
        // Neither `arguments` nor a rest flag — a plain `constructor(a, ...rest)`
        // registered only with its rest position.
        js_register_class_constructor_flags(cid as i64, 0, 0, 1);

        let args = [11.0, 22.0, 33.0];
        let slots = unsafe { constructor_user_arg_slots(cid, 2, args.as_ptr(), args.len()) };
        assert_eq!(slots.len(), 2);
        assert_eq!(slots[0], 11.0);
        assert_eq!(array_of(slots[1]).1, 2);
    }

    #[test]
    fn a_constructor_with_no_trailing_array_stays_positional() {
        let cid = key(4);
        // An unregistered constructor: positional, padded to the declared
        // parameter count.
        let args = [11.0];
        let slots = unsafe { constructor_user_arg_slots(cid, 2, args.as_ptr(), 1) };
        assert_eq!(slots.len(), 2);
        assert_eq!(slots[0], 11.0);
        assert_eq!(slots[1].to_bits(), crate::value::TAG_UNDEFINED);
    }
}
