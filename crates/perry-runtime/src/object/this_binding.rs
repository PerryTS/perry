//! `this` / `new.target` / static-`this` binding state for method dispatch
//! (split out of `object/mod.rs`, behavior-preserving).

use super::*;

use std::cell::Cell;

crate::perry_thread_local! {
    pub(crate) static NEW_TARGET: Cell<u64> = const { Cell::new(crate::value::TAG_UNDEFINED) };
    /// The function whose `[[Construct]]` is entered next (`set_construct_callee`).
    static CONSTRUCT_CALLEE: Cell<u64> = const { Cell::new(crate::value::TAG_UNDEFINED) };
    // One-shot receiver override for STATIC method bodies. A compiled static
    // method's `this` slot is a compile-time class-ref literal, so without this override
    // `C.m.call({})` / `D.m()` (inherited) would run with `this === C` and static
    // private brand checks could never throw (test262 class/elements
    // static-private-*). Armed by the dynamic dispatch paths that know the
    // real receiver (`js_class_static_method_call`, the Function.prototype
    // call/apply arms for a static bound-method value); consumed (take
    // semantics) by `js_static_this_resolve` in the static-method prologue.
    // Direct compiled calls never arm it, so they keep the lexical class-ref.
    static STATIC_THIS_OVERRIDE: Cell<(bool, u64)> =
        const { Cell::new((false, crate::value::TAG_UNDEFINED)) };
}
/// Lexical ClassDefinitionEvaluation owner for static method/accessor
/// dispatch. Unlike the `this` argument, this is not replaced by `.call`'s
/// visible receiver. A stack makes nested dispatch frame-local.
///
/// A field of the per-thread record of frame-marked stacks
/// ([`crate::exception::marks::CatchStacks`]).
static STATIC_PRIVATE_OWNER_STACK: crate::exception::marks::CatchStackKey<u64> =
    crate::exception::marks::CatchStackKey::new(|stacks| &stacks.static_private_owner);

/// Push the static-private owner for the calling frame's dispatch.
#[inline(always)]
pub(crate) fn static_private_owner_push(value: f64) {
    static_private_owner_push_at(crate::exception::frame_mark(), value);
}

/// Push the static-private owner for the dispatch the frame `mark` names.
pub(crate) fn static_private_owner_push_at(mark: usize, value: f64) {
    STATIC_PRIVATE_OWNER_STACK.with(|stack| stack.borrow_mut().push(mark, value.to_bits()));
}

pub(crate) fn static_private_owner_pop() {
    STATIC_PRIVATE_OWNER_STACK.with(|stack| {
        stack.borrow_mut().pop();
    });
}

pub(crate) fn static_private_owner_current() -> Option<f64> {
    STATIC_PRIVATE_OWNER_STACK.with(|stack| stack.borrow().last().copied().map(f64::from_bits))
}

/// The owner for a body of `class_id` on `receiver`: a static body has no
/// instance receiver of its own, so on an instance the owner is of a caller.
pub(crate) fn static_private_owner_for(receiver: f64, class_id: u32) -> Option<f64> {
    static_private_owner_current().filter(|_| {
        !super::class_registry::borrowed_method::inherits_first_evaluation(receiver, class_id)
    })
}

pub(crate) fn static_private_owner_unwind_to(sp: usize) {
    STATIC_PRIVATE_OWNER_STACK.with(|stack| {
        stack.borrow_mut().unwind_to(sp);
    });
}

#[cfg(any(target_os = "wasi", all(test, not(windows))))]
pub(crate) fn static_private_owner_restore_depth(depth: usize) {
    STATIC_PRIVATE_OWNER_STACK.with(|stack| {
        stack.borrow_mut().restore_depth(depth);
    });
}

pub(crate) fn static_private_owner_check_marks(sp: usize) {
    STATIC_PRIVATE_OWNER_STACK.with(|stack| {
        crate::exception::marks::check_marks(stack.borrow().marks(), sp, "static_private_owner")
    });
}

#[cfg(test)]
pub(crate) fn static_private_owner_depth() -> usize {
    STATIC_PRIVATE_OWNER_STACK.with(|stack| stack.borrow().len())
}

/// Arm the static-`this` override unconditionally (used by the call/apply
/// receiver paths, which take precedence over the inner dynamic dispatch).
pub(crate) fn static_this_arm(value: f64) {
    STATIC_THIS_OVERRIDE.with(|c| c.set((true, value.to_bits())));
}

/// Arm the static-`this` override only when no outer caller has already armed
/// it — `js_class_static_method_call` runs INSIDE the call/apply plumbing, and
/// the outermost receiver (the `.call(x)` thisArg) must win.
pub(crate) fn static_this_arm_if_unarmed(value: f64) {
    STATIC_THIS_OVERRIDE.with(|c| {
        if !c.get().0 {
            c.set((true, value.to_bits()));
        }
    });
}

/// Disarm without consuming (paired with arm sites as a safety net in case
/// the invoked target never reached a static-method prologue).
pub(crate) fn static_this_disarm() {
    STATIC_THIS_OVERRIDE.with(|c| c.set((false, crate::value::TAG_UNDEFINED)));
}

/// Arm the static-`this` override with a class constructor ref. Emitted by
/// codegen immediately before a direct call to an INHERITED static method
/// (`D.f()` where `f` lives on a parent class) so the body sees the dispatch
/// base (`this === D`) instead of the lexical defining class — spec
/// OrdinaryCallBindThis for `D.f()`, and what makes static-private brand
/// checks on subclass receivers throw (test262 static-private-method-
/// subclass-receiver).
// #1561-style force-keep: only generated IR calls this.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_STATIC_THIS_ARM_CLASSREF: extern "C" fn(u32) = js_static_this_arm_classref;

#[unsafe(no_mangle)]
pub extern "C" fn js_static_this_arm_classref(class_id: u32) {
    if class_id != 0 {
        static_this_arm(native_module::class_constructor_ref_value(class_id));
    }
}

/// Arm the static-`this` override with an arbitrary receiver value. Emitted
/// by the codegen static-dispatch tower (`D.f()` where the receiver is a
/// class-ref expression and the method resolves on a parent class at compile
/// time) right before the direct call.
// #1561-style force-keep: only generated IR calls this.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_STATIC_THIS_ARM_VALUE: extern "C" fn(f64) = js_static_this_arm_value;

#[unsafe(no_mangle)]
pub extern "C" fn js_static_this_arm_value(value: f64) {
    static_this_arm(value);
}

/// Static-method prologue `this` resolution: take the armed override if any,
/// else the lexical class-ref the codegen passes in.
// #1561-style force-keep: only generated IR calls this.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_STATIC_THIS_RESOLVE: extern "C" fn(f64) -> f64 = js_static_this_resolve;

#[unsafe(no_mangle)]
pub extern "C" fn js_static_this_resolve(default_this: f64) -> f64 {
    STATIC_THIS_OVERRIDE.with(|c| {
        let (armed, bits) = c.get();
        if armed {
            c.set((false, crate::value::TAG_UNDEFINED));
            f64::from_bits(bits)
        } else {
            default_this
        }
    })
}

/// Keepalive anchor — `js_this_coerce_sloppy` is called only from generated
/// code (a sloppy body's receiver prologue).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_THIS_COERCE_SLOPPY: extern "C" fn(f64) -> f64 = js_this_coerce_sloppy;
/// [`js_static_this_resolve`] for a static method of class `class_id`: the
/// armed override if any, else the class's function object, cached in the
/// method's own zero-initialised `slot` (the object is pinned, so the cached
/// bits never go stale) — no per-call class-table lookup.
// #1561-style force-keep: only generated IR calls this.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_STATIC_THIS_RESOLVE_CLASS: unsafe extern "C" fn(i32, *mut f64) -> f64 =
    js_static_this_resolve_class;

/// # Safety
/// `slot` is null or the calling static method's own `double` cache global.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_static_this_resolve_class(class_id: i32, slot: *mut f64) -> f64 {
    let armed = STATIC_THIS_OVERRIDE.with(|c| {
        let (armed, bits) = c.get();
        if armed {
            c.set((false, crate::value::TAG_UNDEFINED));
        }
        armed.then_some(bits)
    });
    if let Some(bits) = armed {
        return f64::from_bits(bits);
    }
    if !slot.is_null() && (*slot).to_bits() != 0 {
        return *slot;
    }
    let value = super::class_value::class_value(class_id as u32);
    if !slot.is_null() {
        // GC_STORE_AUDIT(ROOT): a compiled cache slot holding a PINNED class
        // function object (never moves), also rooted by the class-value table.
        *slot = value;
    }
    value
}

/// OrdinaryCallBindThis for a non-strict body: `undefined`/`null` become
/// `globalThis`, a boolean/string/number/BigInt/Symbol its wrapper object;
/// objects and class refs are unchanged. Emitted at the entry of a sloppy body
/// that reads its receiver (the `this` parameter,
/// `perry_abi::JS_BODY_THIS_PARAM`) — skipped for an ordinary object. Can
/// allocate: a GC safepoint.
#[unsafe(no_mangle)]
pub extern "C" fn js_this_coerce_sloppy(value: f64) -> f64 {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    if jv.is_undefined() || jv.is_null() {
        return js_get_global_this();
    }
    if jv.is_bool() {
        return crate::builtins::js_boxed_boolean_new(value);
    }
    if jv.is_any_string() {
        return crate::builtins::js_boxed_string_new(value, 1);
    }
    if jv.is_bigint() {
        return crate::builtins::js_boxed_bigint_new(value);
    }
    if unsafe { crate::symbol::js_is_symbol(value) } != 0 {
        return crate::builtins::js_boxed_symbol_new(value);
    }
    // #5515: a class reference is an INT32-tagged class id, but it is
    // conceptually the class constructor OBJECT, not a primitive number.
    // `C.viaFn()` / `f.call(C)` bind `this` to the class ref; boxing it as a
    // Number here (the `is_int32()` arm below) makes a regular-function static
    // data property observe `this !== C` and lose access to the static chain.
    // Return the class ref unchanged so `this === C` and `this.staticData` work.
    if class_ref_id(value).is_some() {
        return value;
    }
    let bits = value.to_bits();
    if jv.is_number() && ((bits >> 48) != 0 || bits <= crate::gc::GC_HEADER_SIZE as u64) {
        return crate::builtins::js_boxed_number_new(value);
    }
    value
}

/// Read the current `new.target` value for ordinary function bodies.
#[unsafe(no_mangle)]
pub extern "C" fn js_new_target_get() -> f64 {
    NEW_TARGET.with(|c| f64::from_bits(c.get()))
}

/// Set `new.target` and return the previous value. Code that sets it for the
/// duration of a call roots the previous value with
/// `RuntimeHandleScope::root_new_target_save` (or `js_new_target_enter`): a
/// landing pad that truncates the handle stack past that save puts the value
/// back when the call throws.
#[unsafe(no_mangle)]
pub extern "C" fn js_new_target_set(value: f64) -> f64 {
    CONSTRUCT_CALLEE.with(|c| c.set(crate::value::TAG_UNDEFINED));
    NEW_TARGET.with(|c| f64::from_bits(c.replace(value.to_bits())))
}

/// A runtime construct path, having set `new.target`, is about to call `callee` as
/// a `[[Construct]]`. The `new.target` cell stays the innermost construction's
/// through every call inside it; this names the one activation, and a body with
/// its own `new.target` binding takes it first thing ([`take_construct_callee`],
/// [`js_new_target_own`]). Untaken, it ends with the `new.target` it goes with.
pub(crate) fn set_construct_callee(callee: f64) {
    CONSTRUCT_CALLEE.with(|c| c.set(callee.to_bits()));
}

/// Whether the activation of `closure` that is just starting is a `[[Construct]]`.
pub(crate) fn take_construct_callee(closure: *const crate::closure::ClosureHeader) -> bool {
    let callee = CONSTRUCT_CALLEE.with(|c| c.replace(crate::value::TAG_UNDEFINED));
    callee == crate::value::js_nanbox_pointer(closure as i64).to_bits()
}

/// `new.target` of the activation of the native `closure` that is just
/// starting: `undefined` for a plain `[[Call]]`. Read first, before any call,
/// and once: the read spends the answer.
pub(crate) fn own_new_target(closure: *const crate::closure::ClosureHeader) -> f64 {
    if take_construct_callee(closure) {
        js_new_target_get()
    } else {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    }
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_NEW_TARGET_OWN: extern "C" fn(*const crate::closure::JsFunctionInfo) -> f64 =
    js_new_target_own;

/// Entry of a constructible compiled body that reads `new.target` (a function or
/// closure that is neither async nor a generator; methods, accessors, static
/// methods, async functions and generators bind `undefined` at compile time):
/// this activation's `new.target`. It is the cell's only when the
/// activation is the `[[Construct]]` a runtime path just entered, named by the
/// body's static `info`; every other activation, a plain call made inside a
/// constructor body included, has `undefined`.
#[unsafe(no_mangle)]
pub extern "C" fn js_new_target_own(info: *const crate::closure::JsFunctionInfo) -> f64 {
    let callee = crate::value::JSValue::from_bits(
        CONSTRUCT_CALLEE.with(|c| c.replace(crate::value::TAG_UNDEFINED)),
    );
    if callee.is_pointer() && crate::closure::get_valid_info(callee.as_pointer()) == info {
        return js_new_target_get();
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Compiled `new`: publish `value` as `new.target` around the constructor
/// call and return the displaced value. The save sits on the handle stack
/// above the height the compiled frame read on entering its handler scope, so
/// the frame's own landing pad restores it when the call throws.
#[unsafe(no_mangle)]
pub extern "C" fn js_new_target_enter(value: f64) -> f64 {
    let previous = js_new_target_set(value);
    crate::gc::new_target_save_push(previous.to_bits());
    previous
}

/// Compiled `new`: end the innermost bridge after its call returned.
#[unsafe(no_mangle)]
pub extern "C" fn js_new_target_leave() {
    if let Some(previous) = crate::gc::new_target_save_pop_top() {
        NEW_TARGET.with(|c| c.set(previous));
    }
}

/// A landing pad truncated the handle stack past `new.target` saves: put back
/// the value the oldest of them displaced.
pub(crate) fn new_target_restore_after_throw(bits: u64) {
    CONSTRUCT_CALLEE.with(|c| c.set(crate::value::TAG_UNDEFINED));
    NEW_TARGET.with(|c| c.set(bits));
}

/// Publish the construction target while a runtime-dispatched super call runs.
/// Inline construction can keep new.target only in generated locals, so recover
/// its identity from the receiver when no dynamic target is already active.
/// An explicit Reflect.construct target must win, even if its class differs.
/// A throw is covered by the bridge's landing-pad restore.
pub(crate) struct SuperNewTargetScope<'scope> {
    previous: crate::gc::RuntimeHandle<'scope>,
}

impl<'scope> SuperNewTargetScope<'scope> {
    pub(crate) fn bind(scope: &'scope crate::gc::RuntimeHandleScope, receiver: f64) -> Self {
        let previous = scope.root_new_target_save(js_new_target_get());
        if previous.get_nanbox_f64().to_bits() == crate::value::TAG_UNDEFINED {
            let target = super::private_evaluation_brand_value(receiver).or_else(|| unsafe {
                let value = crate::value::JSValue::from_bits(receiver.to_bits());
                if !value.is_pointer() {
                    return None;
                }
                let obj = value.as_pointer::<super::ObjectHeader>();
                if !super::object_is_shaped(obj) || (*obj).class_id == 0 {
                    return None;
                }
                Some(super::class_constructor_ref_value(
                    crate::object::class_registry::member_class_id((*obj).class_id),
                ))
            });
            if let Some(target) = target {
                js_new_target_set(target);
            }
        }
        Self { previous }
    }
}

impl Drop for SuperNewTargetScope<'_> {
    fn drop(&mut self) {
        js_new_target_set(self.previous.get_nanbox_f64());
    }
}

/// GC mutable-root scanner for the dispatch-binding cells: `new.target`, the
/// construct callee, the one-shot static-`this` override, the static private-owner stack and
/// the receivers being joined. Each
/// holds a NaN-boxed heap value (a constructor, a receiver) for the duration
/// of a call, in plain thread-local storage the collector cannot see, so it
/// marks them and rewrites them when a moving collection relocates the value
/// (the #1813 class: a stale pre-move pointer read after a nested collection).
/// Non-pointer tags flow through `visit_nanbox_u64_slot` as no-ops, so an
/// idle cell is safe to scan.
pub fn scan_dispatch_binding_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    NEW_TARGET.with(|c| {
        let mut bits = c.get();
        if visitor.visit_nanbox_u64_slot(&mut bits) {
            c.set(bits);
        }
    });
    CONSTRUCT_CALLEE.with(|c| {
        let mut bits = c.get();
        if visitor.visit_nanbox_u64_slot(&mut bits) {
            c.set(bits);
        }
    });
    STATIC_THIS_OVERRIDE.with(|c| {
        let (armed, mut bits) = c.get();
        if visitor.visit_nanbox_u64_slot(&mut bits) {
            c.set((armed, bits));
        }
    });
    STATIC_PRIVATE_OWNER_STACK.with(|stack| {
        for bits in stack.borrow_mut().iter_mut() {
            visitor.visit_nanbox_u64_slot(bits);
        }
    });
    DERIVED_SUPER_BINDING_STACK.with(|stack| {
        for entry in stack.borrow_mut().iter_mut() {
            visitor.visit_nanbox_u64_slot(&mut entry.this_bits);
            visitor.visit_nanbox_u64_slot(&mut entry.bound_bits);
        }
    });
    crate::array::join_receivers::scan_join_receivers_mut(visitor);
}

/// One active derived-constructor activation: its `super()` binding cell, the
/// object it constructs, and its class.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct DerivedSuperBinding {
    /// The constructor's `i1` binding cell (a native alloca).
    slot: usize,
    /// The receiver the activation constructs (NaN-boxed; a GC root, see
    /// [`scan_dispatch_binding_roots_mut`]).
    this_bits: u64,
    /// The `this` an arrow function's `super()` bound, which is another object
    /// when the parent constructor returned one (NaN-boxed, a GC root;
    /// `undefined` until then). The entry is still found by `this_bits`, which
    /// is what the arrow functions captured.
    bound_bits: u64,
    /// The class whose constructor body this is (0 = not known to codegen).
    class_id: u32,
}

/// Active derived-constructor `super()` binding cells. An arrow created
/// inside a constructor has its own codegen context, so it cannot name the
/// outer function's alloca directly; this stack gives it the exact live
/// binding cell without turning the state into a process-global boolean.
///
/// An arrow finds ITS constructor's entry by the receiver it captured and
/// the class it was written in, never by position: the top entry belongs
/// to whichever derived constructor is running now, which is another
/// object's when the arrow (written in a constructor that finished long
/// ago) runs inside a different constructor's `super()`.
///
/// A field of the per-thread record of frame-marked stacks
/// ([`crate::exception::marks::CatchStacks`]).
static DERIVED_SUPER_BINDING_STACK: crate::exception::marks::CatchStackKey<DerivedSuperBinding> =
    crate::exception::marks::CatchStackKey::new(|stacks| &stacks.derived_super_binding);

/// The entry of the innermost active activation constructing
/// `this_bits` as class `class_id` (0 on either side matches any class), or
/// `None` when that constructor is not running: its binding is then settled
/// and an arrow written in it reads `this` freely.
fn with_derived_binding<R>(
    this_bits: u64,
    class_id: u32,
    read: impl FnOnce(&mut DerivedSuperBinding) -> R,
) -> Option<R> {
    DERIVED_SUPER_BINDING_STACK.with(|stack| {
        stack
            .borrow_mut()
            .iter_mut()
            .rev()
            .find(|entry| {
                entry.this_bits == this_bits
                    && (class_id == 0 || entry.class_id == 0 || entry.class_id == class_id)
            })
            .map(read)
    })
}

/// Open the binding scope of the calling compiled constructor. The entry
/// belongs to the caller's frame (`caller_frame_mark`): the constructor's own
/// landing pads keep it; an in-`try` scope of an inlined constructor is closed
/// by its pad action (perry-codegen `stmt::eh_actions`).
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn js_derived_super_scope_push(slot: *mut u8, this: f64, class_id: u32) {
    derived_super_scope_push_at(crate::exception::caller_frame_mark(), slot, this, class_id);
}

pub(crate) fn derived_super_scope_push_at(mark: usize, slot: *mut u8, this: f64, class_id: u32) {
    let entry = DerivedSuperBinding {
        slot: slot as usize,
        this_bits: this.to_bits(),
        bound_bits: crate::value::TAG_UNDEFINED,
        class_id,
    };
    DERIVED_SUPER_BINDING_STACK.with(|stack| stack.borrow_mut().push(mark, entry));
}

#[unsafe(no_mangle)]
pub extern "C" fn js_derived_super_scope_pop() {
    DERIVED_SUPER_BINDING_STACK.with(|stack| {
        stack.borrow_mut().pop();
    });
}

pub(crate) fn derived_super_binding_len() -> usize {
    DERIVED_SUPER_BINDING_STACK.with(|stack| stack.borrow().len())
}

pub(crate) fn derived_super_binding_truncate(depth: usize) {
    DERIVED_SUPER_BINDING_STACK.with(|stack| stack.borrow_mut().truncate(depth));
}

pub(crate) fn derived_super_binding_unwind_to(sp: usize) {
    DERIVED_SUPER_BINDING_STACK.with(|stack| {
        stack.borrow_mut().unwind_to(sp);
    });
}

#[cfg(any(target_os = "wasi", all(test, not(windows))))]
pub(crate) fn derived_super_binding_restore_depth(depth: usize) {
    DERIVED_SUPER_BINDING_STACK.with(|stack| {
        stack.borrow_mut().restore_depth(depth);
    });
}

pub(crate) fn derived_super_binding_check_marks(sp: usize) {
    DERIVED_SUPER_BINDING_STACK.with(|stack| {
        crate::exception::marks::check_marks(stack.borrow().marks(), sp, "derived_super_binding")
    });
}

/// Bind the `this` of the derived constructor an arrow was written in (the
/// activation constructing `this` as `class_id`) to `bound` from that arrow's
/// `super()`.
/// The base constructor has already run when this is called; a duplicate
/// therefore throws at binding time, as required by EvaluateCall(super()).
#[unsafe(no_mangle)]
pub extern "C" fn js_derived_super_bind_current(this: f64, class_id: u32, bound: f64) -> f64 {
    let refused = with_derived_binding(this.to_bits(), class_id, |entry| {
        let slot = entry.slot as *mut u8;
        unsafe {
            if slot.read() != 0 {
                return true;
            }
            // GC_STORE_AUDIT(STACK): generated derived-constructor binding cell
            // stores a pointer-free byte.
            slot.write(1);
        }
        // GC_STORE_AUDIT(ROOT): scanned by `scan_dispatch_binding_roots_mut`.
        entry.bound_bits = bound.to_bits();
        false
    });
    if refused == Some(true) {
        return crate::error::js_throw_reference_error_super_called_twice();
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Throw when a separately-emitted arrow reads its derived constructor's
/// lexical `this` (`this`, constructed as `class_id`) before that
/// constructor's `super()` has initialized it. A constructor that is no
/// longer running has no entry, and its arrows read `this` freely. Returns the
/// bound `this`.
#[unsafe(no_mangle)]
pub extern "C" fn js_derived_this_check_current(this: f64, class_id: u32) -> f64 {
    let entry = with_derived_binding(this.to_bits(), class_id, |entry| {
        let initialized = unsafe { (entry.slot as *const u8).read() } != 0;
        (initialized, entry.bound_bits)
    });
    match entry {
        Some((false, _)) => crate::error::js_throw_reference_error_this_before_super(),
        Some((true, bound)) if bound != crate::value::TAG_UNDEFINED => f64::from_bits(bound),
        _ => this,
    }
}

/// Prologue of a static method's closure-convention entry
/// (`<static body>__clo`): the call's `this` (the entry's receiver parameter,
/// passed by whatever called the function object: `C.m()`, `f.call(x)`, a bare
/// `f()`) becomes the body's `this`; class `class_id` (the declaring class) is its
/// static-private owner, whatever the receiver. Paired with
/// [`js_static_method_entry_leave`] after the body returns.
// #1561-style force-keep: only generated IR calls this.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_STATIC_METHOD_ENTRY_ENTER: extern "C" fn(u32, u64) = js_static_method_entry_enter;

/// The owner entry belongs to the calling static method's frame
/// (`caller_frame_mark`): its own landing pads keep it, its epilogue pops it.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn js_static_method_entry_enter(class_id: u32, this_bits: u64) {
    let mark = crate::exception::caller_frame_mark();
    super::private_lexical_brand_push_at(mark, f64::from_bits(crate::value::TAG_UNDEFINED));
    static_method_entry_enter_at(mark, class_id, this_bits);
}

fn static_method_entry_enter_at(mark: usize, class_id: u32, this_bits: u64) {
    // Minting the owner's function object allocates: root `this` across it.
    let this_scope = crate::gc::RuntimeHandleScope::new();
    let this = this_scope.root_nanbox_f64(f64::from_bits(this_bits));
    static_private_owner_push_at(mark, super::class_value::class_value(class_id));
    static_this_arm(this.get_nanbox_f64());
}

/// Prologue of the closure-convention entry of a static method declared by a
/// per-evaluation class (`ClassExprFresh`): as [`js_static_method_entry_enter`],
/// except that the body runs in the evaluation the function object belongs
/// to. That evaluation is the function object's one capture, its home class
/// object (`define_class_object_own_properties`), so `const f = C.s; f()` and
/// `C.s.call(D)` read `C`'s environment, as `C.s()` does. A function object
/// without a home (the template's shared function object) runs as
/// [`js_static_method_entry_enter`] does.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_STATIC_METHOD_ENTRY_ENTER_HOME: extern "C" fn(u32, u64, i64) =
    js_static_method_entry_enter_home;

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn js_static_method_entry_enter_home(class_id: u32, this_bits: u64, callee: i64) {
    let mark = crate::exception::caller_frame_mark();
    let home = if callee == 0 {
        crate::value::TAG_UNDEFINED
    } else {
        crate::closure::js_closure_get_capture_bits(
            callee as *const crate::closure::ClosureHeader,
            0,
        )
    };
    let home = f64::from_bits(home);
    let is_home = super::class_registry::is_class_object_value(home)
        && crate::object::object_member_class_id(
            crate::value::JSValue::from_bits(home.to_bits()).as_pointer::<super::ObjectHeader>(),
        ) == class_id;
    // A private static method of the template's first evaluation has the class
    // reference as its home; a function object without a home names no evaluation.
    let brand = if is_home || super::class_ref_id(home) == Some(class_id) {
        home
    } else {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    };
    let this = f64::from_bits(this_bits);
    super::static_lexical_brand_push(mark, brand, this, class_id);
    if !is_home {
        static_method_entry_enter_at(mark, class_id, this_bits);
        return;
    }
    static_private_owner_push_at(mark, home);
    static_this_arm(f64::from_bits(this_bits));
}

/// Prologue of `<method>__eclo`, the code of the function object a
/// per-evaluation class's prototype holds for one of its methods: the body
/// runs in the evaluation the function object belongs to, its home class
/// object (its one capture), as a call through that evaluation's method value
/// always has (`call_vtable_method_value`'s private brand). A function object
/// without a home runs in its receiver's evaluation. Returns the depth
/// [`js_class_method_entry_leave`] restores.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_CLASS_METHOD_ENTRY_ENTER_HOME: extern "C" fn(u32, u64, i64) -> i64 =
    js_class_method_entry_enter_home;

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn js_class_method_entry_enter_home(
    class_id: u32,
    this_bits: u64,
    callee: i64,
) -> i64 {
    // The brand entry belongs to the calling method's frame.
    let mark = crate::exception::caller_frame_mark();
    let this = f64::from_bits(this_bits);
    let home = method_entry_home(callee);
    // The evaluation that built an instance is a class object.
    let own = super::field_get_set::template_evaluated_again()
        && super::field_get_set::is_built_by_evaluation(this, home)
        && is_evaluation_of_template(home, class_id);
    let brand = if own {
        home
    } else {
        let brand = method_entry_brand(class_id, this, home);
        super::field_get_set::note_borrowed_receiver(this, brand);
        brand
    };
    let depth = derived_super_binding_len();
    super::private_lexical_brand_push_for(mark, brand, this);
    depth as i64
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_CLASS_METHOD_ENTRY_ENTER_CAPTURES: extern "C" fn(u32, u64, i64, i32) -> i64 =
    js_class_method_entry_enter_captures;

/// [`js_class_method_entry_enter_home`] for a body that reads the class's
/// captured variables from its receiver: a receiver of another evaluation does
/// not have them (`class_registry/borrowed_method.rs`). `captures_only` says
/// that the body reads nothing else of its evaluation: an instance of this
/// very evaluation then needs no entry, and the depth is -1.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn js_class_method_entry_enter_captures(
    class_id: u32,
    this_bits: u64,
    callee: i64,
    captures_only: i32,
) -> i64 {
    let mark = crate::exception::caller_frame_mark();
    let this = f64::from_bits(this_bits);
    let home = method_entry_home(callee);
    let own = super::field_get_set::is_built_by_evaluation(this, home)
        && is_evaluation_of_template(home, class_id);
    if own && captures_only != 0 && super::field_get_set::receiver_answers_without_entry(this) {
        return -1;
    }
    let brand = if own {
        home
    } else {
        method_entry_brand(class_id, this, home)
    };
    let depth = derived_super_binding_len();
    super::private_lexical_brand_push_for(mark, brand, this);
    if !own {
        super::field_get_set::note_borrowed_receiver(this, brand);
        if let Some(evaluation) =
            super::field_get_set::current_private_lexical_brand_value(class_id)
        {
            super::class_registry::borrowed_method::arm_borrowed_method(
                class_id,
                Some(evaluation),
                this,
            );
        }
    }
    depth as i64
}

/// The evaluation the method function object `callee` belongs to: its home.
#[inline(always)]
fn method_entry_home(callee: i64) -> f64 {
    f64::from_bits(if callee == 0 {
        crate::value::TAG_UNDEFINED
    } else {
        crate::closure::js_closure_get_capture_bits(
            callee as *const crate::closure::ClosureHeader,
            0,
        )
    })
}

/// Whether the class object `home` is an evaluation of the class `class_id`.
#[inline(always)]
fn is_evaluation_of_template(home: f64, class_id: u32) -> bool {
    let object = crate::value::JSValue::from_bits(home.to_bits()).as_pointer();
    crate::object::object_member_class_id(object) == class_id
}

/// The brand of a call on `this` of a method whose home is `home`.
#[inline(always)]
fn method_entry_brand(class_id: u32, this: f64, home: f64) -> f64 {
    if super::class_registry::is_class_object_value(home)
        && is_evaluation_of_template(home, class_id)
    {
        return home;
    }
    let recorded = super::private_evaluation_brand_value(this);
    // A method of the template's first evaluation has its own class value for
    // home, not the receiver's evaluation. Only that evaluation's instances,
    // which carry no brand, answer for it.
    if super::class_method_home_id(home) == Some(class_id)
        && (recorded.is_some()
            || !super::class_registry::borrowed_method::is_instance_of_first_evaluation(
                this, class_id,
            ))
    {
        return super::class_constructor_ref_value(class_id);
    }
    recorded.unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED))
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_CLASS_METHOD_ENTRY_LEAVE: extern "C" fn(i64) = js_class_method_entry_leave;

/// Epilogue of `<method>__eclo`: drops what
/// [`js_class_method_entry_enter_home`] set up, if it set up anything.
#[unsafe(no_mangle)]
pub extern "C" fn js_class_method_entry_leave(depth: i64) {
    if depth < 0 {
        return;
    }
    super::private_lexical_brand_pop();
    derived_super_binding_truncate(depth as usize);
}

/// Epilogue of a static method's closure-convention entry: pops the owner and
/// the lexical brand the prologue pushed and drops an override the body never consumed.
// #1561-style force-keep: only generated IR calls this.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_STATIC_METHOD_ENTRY_LEAVE: extern "C" fn() = js_static_method_entry_leave;

#[unsafe(no_mangle)]
pub extern "C" fn js_static_method_entry_leave() {
    super::private_lexical_brand_pop();
    static_private_owner_pop();
    static_this_disarm();
}

#[cfg(test)]
mod tests {
    extern "C" fn constructed_body(
        _: *const crate::closure::ClosureHeader,
        _: crate::closure::JsThis,
    ) -> f64 {
        0.0
    }
    extern "C" fn called_body(
        _: *const crate::closure::ClosureHeader,
        _: crate::closure::JsThis,
    ) -> f64 {
        0.0
    }

    /// The entry keeps both the instance the arrows captured and the object
    /// `super()` bound across a moving collection.
    #[test]
    fn an_arrow_bound_this_survives_a_collection() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let object = || {
            let object = crate::object::js_object_alloc(0, 0);
            scope.root_nanbox_f64(crate::value::js_nanbox_pointer(object as i64))
        };
        let (instance, returned) = (object(), object());
        let mut called = 0u8;
        super::js_derived_super_scope_push(&mut called, instance.get_nanbox_f64(), 7);
        super::js_derived_super_bind_current(
            instance.get_nanbox_f64(),
            7,
            returned.get_nanbox_f64(),
        );
        crate::gc::gc_collect_minor();
        let bound = super::js_derived_this_check_current(instance.get_nanbox_f64(), 7);
        let other_class = super::js_derived_this_check_current(instance.get_nanbox_f64(), 8);
        super::js_derived_super_scope_pop();
        assert_eq!(called, 1);
        assert_eq!(bound.to_bits(), returned.get_nanbox_f64().to_bits());
        assert_eq!(other_class.to_bits(), instance.get_nanbox_f64().to_bits());
    }

    #[test]
    fn own_new_target_is_the_cells_only_for_the_construct_it_names() {
        let constructed_info = crate::fn_info!(constructed_body, 0);
        let called_info = crate::fn_info!(called_body, 0);
        let scope = crate::gc::RuntimeHandleScope::new();
        let constructed = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
            crate::closure::js_closure_alloc(constructed_info, 0) as i64,
        ));
        let target = 7.0;
        let previous = super::js_new_target_set(target);

        // A plain call made first thing inside the construction is not it.
        super::set_construct_callee(constructed.get_nanbox_f64());
        assert_eq!(
            super::js_new_target_own(called_info).to_bits(),
            crate::value::TAG_UNDEFINED
        );
        // The signal is spent by the first read, whichever body made it.
        assert_eq!(
            super::js_new_target_own(constructed_info).to_bits(),
            crate::value::TAG_UNDEFINED
        );

        super::set_construct_callee(constructed.get_nanbox_f64());
        assert_eq!(super::js_new_target_own(constructed_info), target);
        assert_eq!(super::js_new_target_get(), target);

        super::js_new_target_set(previous);
    }

    #[test]
    fn sloppy_coercion_wraps_a_symbol_and_keeps_an_object() {
        let symbol = unsafe { crate::symbol::js_symbol_new_empty() };
        let wrapped = super::js_this_coerce_sloppy(symbol);
        assert_eq!(unsafe { crate::symbol::js_is_symbol(wrapped) }, 0);
        let (_, payload) = crate::builtins::boxed_primitive_payload(wrapped)
            .expect("a sloppy Symbol receiver becomes its wrapper object");
        assert_eq!(payload.to_bits(), symbol.to_bits());

        assert_eq!(
            super::js_this_coerce_sloppy(wrapped).to_bits(),
            wrapped.to_bits()
        );
    }
}
