include!("private_evaluation_storage.rs");

crate::perry_thread_local! {
    static PRIVATE_METHOD_OWNER_HINT: std::cell::RefCell<Option<(u32, &'static str)>> =
        std::cell::RefCell::new(None);
}
/// A field of the per-thread record of frame-marked stacks
/// ([`crate::exception::marks::CatchStacks`]).
static PRIVATE_MEMBER_ACCESS_HINTS: crate::exception::marks::CatchStackKey<
    PrivateMemberAccessHint,
> = crate::exception::marks::CatchStackKey::new(|stacks| &stacks.private_member_access_hints);

#[derive(Clone)]
pub(crate) struct PrivateMemberAccessHint {
    class_id: u32,
    /// Interned by `intern_private_name`: recording a hint allocates nothing.
    name: &'static str,
    kind: u32,
    is_static: bool,
    is_write: bool,
    brand_owner: Option<u64>,
}

pub(crate) fn private_member_access_hints_unwind_to(sp: usize) {
    PRIVATE_MEMBER_ACCESS_HINTS.with(|hints| {
        hints.borrow_mut().unwind_to(sp);
    });
}

#[cfg(any(target_os = "wasi", all(test, not(windows))))]
pub(crate) fn private_member_access_hints_restore_depth(depth: usize) {
    PRIVATE_MEMBER_ACCESS_HINTS.with(|hints| {
        hints.borrow_mut().restore_depth(depth);
    });
}

pub(crate) fn private_member_access_hints_check_marks(sp: usize) {
    PRIVATE_MEMBER_ACCESS_HINTS.with(|hints| {
        crate::exception::marks::check_marks(
            hints.borrow().marks(),
            sp,
            "private_member_access_hints",
        )
    });
}

#[cfg(any(test, target_os = "wasi"))]
pub(crate) fn private_member_access_hints_depth() -> usize {
    PRIVATE_MEMBER_ACCESS_HINTS.with(|hints| hints.borrow().len())
}

pub(crate) fn take_private_method_owner_hint(method_name: &str) -> Option<u32> {
    PRIVATE_METHOD_OWNER_HINT.with(|hint| {
        let mut hint = hint.borrow_mut();
        match hint.as_ref() {
            Some((class_id, name)) if *name == method_name => {
                let class_id = *class_id;
                *hint = None;
                Some(class_id)
            }
            _ => None,
        }
    })
}

/// The prefix every private class member's storage name carries.
const PRIVATE_MEMBER_PREFIX: &str = "#<perry:private-member:";

/// Cheap rejection for the overwhelmingly common case: an ordinary property
/// name is not a private-member storage name.
///
/// Callers invoke this at THEIR OWN call site, before calling into the
/// private-member helpers, so an ordinary property operation makes no call at
/// all. Folding the guard inside the helpers would leave the call, which is pure
/// overhead for keys that are rejected on their length.
///
/// [`private_member_storage_name`] runs at the TOP of both the generic
/// property read (`js_object_get_field_by_name`) and the generic write
/// (`field_set_by_name`), so every property operation in the program pays it.
/// It reaches that verdict via `str_from_string_header`, which UTF-8-validates
/// the WHOLE key before the prefix compare can reject it — measured at ~7.5%
/// self time in a computed-key read loop, plus its share of `from_utf8`, all
/// of it spent proving that `"k123"` does not begin with `#`.
///
/// A storage name always starts with `#` and is at least `PRIVATE_MEMBER_PREFIX`
/// long, so a length compare and one byte settle it for every ordinary key
/// without validating anything. Only keys that pass this filter — private
/// members and the rare `#`-prefixed user key — go on to the real check.
#[inline(always)]
pub(crate) fn cannot_be_private_member_name(key: *const crate::StringHeader) -> bool {
    if key.is_null() {
        return true;
    }
    // SAFETY: same reads `string_header_as_str` already performs on this
    // pointer (null-checked header, then its payload); no new dereference.
    unsafe {
        if (*key).byte_len as usize <= PRIVATE_MEMBER_PREFIX.len() {
            return true;
        }
        *crate::object::string_header_payload(key) != b'#'
    }
}

/// Is `bytes` (a key's text) spelled in the private namespaces (a private
/// member's or a private field's storage or request name)? Such a key's
/// by-name access belongs to `private_member_get_by_name` /
/// `private_member_set_by_name`: an own-key fast path that answers by
/// spelling (a family layout's, `layout_desc::family_store`) leaves it to
/// them.
pub(crate) fn private_namespace_bytes(bytes: &[u8]) -> bool {
    bytes.starts_with(b"#<perry:private-")
}

fn private_member_storage_name(key: *const crate::StringHeader) -> Option<String> {
    if cannot_be_private_member_name(key) {
        return None;
    }
    let key = unsafe { super::super::has_own_helpers::str_from_string_header(key) }?;
    private_member_storage_name_str(key).map(str::to_string)
}

fn private_member_storage_name_str(key: &str) -> Option<&str> {
    let rest = key.strip_prefix(PRIVATE_MEMBER_PREFIX)?;
    let (_, name) = rest.split_once(':')?;
    name.strip_suffix('>')
}

fn take_private_member_access_hint(name: &str, is_write: bool) -> Option<PrivateMemberAccessHint> {
    PRIVATE_MEMBER_ACCESS_HINTS.with(|hints| {
        let mut hints = hints.borrow_mut();
        let index = hints
            .iter()
            .rposition(|hint| hint.name == name && hint.is_write == is_write)?;
        Some(hints.remove(index))
    })
}

fn private_member_receiver(obj: *const ObjectHeader) -> f64 {
    let bits = obj as u64;
    if matches!(bits >> 48, 0x7FFD | 0x7FFE) {
        f64::from_bits(bits)
    } else {
        f64::from_bits(crate::value::js_nanbox_pointer(obj as i64).to_bits())
    }
}

pub(crate) fn private_member_get_by_name(
    obj: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<f64> {
    if let Some(value) = private_evaluation_field_get(obj, key) {
        return Some(value);
    }
    let name = private_member_storage_name(key)?;
    let hint = take_private_member_access_hint(&name, false)?;
    let receiver = private_member_receiver(obj);
    let _owner = PrivateHintBrandScope::new(hint.brand_owner);
    unsafe {
        match hint.kind {
            1 => {
                if hint.is_static {
                    let _ = take_private_method_owner_hint(&name);
                    return Some(private_static_method_value(hint.class_id, &name, receiver));
                }
                let stable_name =
                    super::super::native_module::intern_class_method_name(hint.class_id, &name);
                Some(super::super::js_class_method_bind(
                    receiver,
                    stable_name.as_ptr(),
                    stable_name.len(),
                ))
            }
            2 | 4 if hint.is_static => {
                super::super::class_registry::class_static_accessor_getter_value(
                    hint.class_id,
                    &name,
                    receiver,
                )
            }
            2 | 4 => super::super::class_registry::class_private_instance_getter_value(
                hint.class_id,
                &name,
                receiver,
            ),
            _ => None,
        }
    }
}

/// The function object `receiver.#name` reads for private static method `name`
/// of `class_id`, in the evaluation the running code belongs to.
pub(crate) fn private_static_method_value(class_id: u32, name: &str, receiver: f64) -> f64 {
    let brand = current_private_lexical_brand(class_id)
        .or_else(|| private_evaluation_brand(receiver, class_id))
        .map_or(receiver, f64::from_bits);
    super::super::native_module::class_private_static_method_value_for_name(class_id, name, brand)
}

/// Invoke a guarded private method from the fused `receiver.#method(args)`
/// lowering. The ordinary dynamic-method tower cannot resolve the internal
/// storage key, while the preceding guard has already validated its brand.
pub(crate) unsafe fn private_member_call_by_name(
    receiver: f64,
    storage_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let (class_id, is_static, name, owner) = take_private_method_call_hint(storage_name)?;
    let _owner = PrivateHintBrandScope::new(owner);

    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    if is_static {
        return Some(super::super::class_registry::js_class_static_method_call(
            receiver.get_nanbox_f64(),
            name.as_ptr(),
            name.len(),
            args_ptr,
            args_len,
        ));
    }

    let (func_ptr, param_count, has_synthetic_arguments, has_rest) =
        super::super::class_registry::class_method_slot_target(class_id, name)?;
    let receiver_value = receiver.get_nanbox_f64();
    let private_brand = current_private_lexical_brand(class_id)
        .map(f64::from_bits)
        .or_else(|| private_evaluation_brand_value(receiver_value))
        .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED));
    super::super::class_registry::borrowed_method::enter_borrowed_method(
        class_id,
        func_ptr,
        Some(private_brand),
        receiver_value,
    );
    let this_bits = receiver_value.to_bits();
    let this = if (this_bits >> 48) == 0x7FFD {
        (this_bits & crate::value::POINTER_MASK) as i64
    } else {
        this_bits as i64
    };
    Some(
        super::super::class_registry::call_vtable_method_with_private_brand(
            func_ptr,
            this,
            args_ptr,
            args_len,
            MethodParams {
                param_count,
                has_synthetic_arguments,
                has_rest,
            },
            private_brand,
        ),
    )
}

pub(crate) fn take_private_method_call_hint(
    storage_name: &str,
) -> Option<(u32, bool, &str, Option<u64>)> {
    let name = private_member_storage_name_str(storage_name)?;
    let hint = take_private_member_access_hint(name, false)?;
    if hint.kind != 1 {
        return None;
    }
    let _ = take_private_method_owner_hint(name);
    Some((hint.class_id, hint.is_static, name, hint.brand_owner))
}

pub(crate) fn private_member_set_by_name(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    value: f64,
) -> bool {
    if private_evaluation_field_set(obj, key, value) {
        return true;
    }
    let Some(name) = private_member_storage_name(key) else {
        return false;
    };
    let Some(hint) = take_private_member_access_hint(&name, true) else {
        return false;
    };
    let receiver = private_member_receiver(obj);
    let _owner = PrivateHintBrandScope::new(hint.brand_owner);
    let applied = unsafe {
        if hint.is_static {
            super::super::class_registry::class_static_accessor_setter_apply(
                hint.class_id,
                &name,
                receiver,
                value,
            )
        } else {
            super::super::class_registry::class_private_instance_setter_apply(
                hint.class_id,
                &name,
                receiver,
                value,
            )
        }
    };
    if !applied {
        throw_private_type_error("Private setter is unavailable");
    }
    true
}

/// Resolve an INSTANCE's private brand for `declaring_class_id` from the
/// evaluation stamped on it (`stamp_private_evaluation_brand`).
///
/// The stamp is the most-derived class evaluation that constructed the
/// instance: `new E()` stamps E's class object even when the private member
/// being accessed was declared by an ancestor. Every ancestor evaluation whose
/// constructor ran on the instance through `super()` is reachable from that
/// stamp by the per-evaluation parent edge each fresh class object pins
/// (`js_class_evaluation_object`), so walk it and answer with the ancestor
/// evaluation belonging to `declaring_class_id`'s template. Comparing only the
/// stamp rejected every legal `this.#x` in an inherited method when both
/// classes are per-evaluation — function-local classes (#11127), and
/// top-level classes that capture a CommonJS-wrapper local such as
/// `const EventEmitter = require("events")` (#11131).
///
/// The walk stops at the first non-class-object heritage (a static ClassRef,
/// a closure, a builtin), which answers `None` exactly as before, and the
/// caller still requires the per-field marker, so a brand found here never
/// admits an uninitialized element.
fn instance_ancestor_evaluation_brand(brand: f64, declaring_class_id: u32) -> Option<u64> {
    super::super::class_constructors::pinned_class_object_for_ancestor(brand, declaring_class_id)
        .map(f64::to_bits)
}

/// The template-level static brand used when no lexical evaluation evidence
/// exists (a plain function nested in a class body, called with an unrelated
/// or absent `this`): the receiver is the declaring class itself, as its
/// template ref (`A.#s`) or as its class object (`self.#s` where `self` is
/// the static block's `this`). A subclass constructor has its own template
/// id and is rejected, as V8 rejects it.
fn static_template_brand(obj: f64, declaring_class_id: u32) -> bool {
    if super::super::class_ref_id(obj) == Some(declaring_class_id) {
        return true;
    }
    if !super::super::class_registry::is_class_object_value(obj) {
        return false;
    }
    let object = JSValue::from_bits(obj.to_bits()).as_pointer::<ObjectHeader>();
    !object.is_null() && crate::object::object_member_class_id(object) == declaring_class_id
}

/// If the lexical class evaluation can be recovered from `brand_owner`,
/// compare `obj` against that exact evaluation. `None` asks callers to retain
/// the existing template-class check for ordinary (single-evaluation) classes.
fn private_evaluation_brand_matches(
    obj: f64,
    brand_owner: f64,
    declaring_class_id: u32,
) -> Option<bool> {
    // A bare class REF receiver names the class's lexical self-binding
    // (`class c { static create() { c.#o = ... } }` — the lru-cache guard
    // pattern, minified into pi's bundle). Codegen hands the runtime the
    // template ref, which carries no per-evaluation brand, so both brand
    // paths below compared None against Some(_) and every closure-nested
    // class expression's static private access threw "did not declare it".
    // A private access with the ref as receiver can only be emitted from
    // inside the class's own body (outside it, `c.#o` is a syntax error),
    // where the self-binding denotes the CURRENT evaluation — the exact
    // verdict the pre-brand static fallback (`class_ref_id(obj) == id`)
    // always gave.
    if crate::object::native_module::class_ref_id(obj) == Some(declaring_class_id) {
        return Some(true);
    }

    if let Some(expected) = running_evaluation(declaring_class_id, Some(brand_owner)) {
        return Some(private_evaluation_brand_is(obj, expected));
    }

    let brand_owner = if super::super::class_registry::is_class_object_value(brand_owner) {
        let captured_owner = super::super::static_private_owner_current().unwrap_or(brand_owner);
        if super::super::class_registry::is_class_object_value(captured_owner)
            && private_evaluation_brand(captured_owner, declaring_class_id).is_some()
        {
            captured_owner
        } else {
            brand_owner
        }
    } else {
        brand_owner
    };
    let expected = private_evaluation_brand(brand_owner, declaring_class_id)?;
    Some(private_evaluation_brand_is(obj, expected))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_private_brand_check(
    obj: f64,
    brand_owner: f64,
    declaring_class_id: u32,
    field_name_ptr: *const u8,
    field_name_len: u32,
    kind: u32,
    is_static: u32,
) -> f64 {
    let false_value = f64::from_bits(crate::value::TAG_FALSE);
    let true_value = f64::from_bits(crate::value::TAG_TRUE);
    if declaring_class_id == 0 || field_name_ptr.is_null() || field_name_len == 0 {
        return false_value;
    }
    if !super::has_property::in_rhs_is_object(obj) {
        // V8 names a field, but a method or accessor by its class.
        let name = if kind == 0 || is_static != 0 {
            String::from_utf8_lossy(unsafe {
                std::slice::from_raw_parts(field_name_ptr, field_name_len as usize)
            })
            .into_owned()
        } else {
            private_class_display_name(declaring_class_id)
        };
        let rhs = unsafe { super::has_property::describe_in_operand(obj) };
        throw_private_type_error(&format!(
            "Cannot use 'in' operator to search for '{name}' in {rhs}"
        ));
    }
    if is_static != 0
        && (crate::proxy_hooks::proxy_is_proxy(obj) != 0
            || !private_static_receiver_is_constructor(obj))
    {
        return false_value;
    }

    let field_name_bytes =
        unsafe { std::slice::from_raw_parts(field_name_ptr, field_name_len as usize) };
    // #10501: a proven-present instance element answers without a marker
    // string; absence is always decided by the general path below.
    if is_static == 0
        && private_instance_access_is_proven(
            obj,
            brand_owner,
            declaring_class_id,
            field_name_bytes,
            kind,
        )
        .is_some()
    {
        return true_value;
    }
    if is_static == 0
        && unsafe {
            evaluated_private_hit(
                obj,
                brand_owner,
                declaring_class_id,
                field_name_bytes,
                kind == 0,
            )
        }
        .is_some_and(|(object, slot)| {
            slot == NO_ELEMENT_SLOT
                || unsafe { *private_slot_address(object, slot) } != crate::value::TAG_HOLE
        })
    {
        return true_value;
    }
    let interned = intern_private_name(field_name_bytes);
    let owned_name;
    let field_name_ptr = match interned {
        Some(name) => name.as_ptr(),
        None => {
            owned_name = field_name_bytes.to_vec();
            owned_name.as_ptr()
        }
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_root = scope.root_nanbox_f64(obj);
    let brand_owner_root = scope.root_nanbox_f64(brand_owner);
    let owner_scope =
        PrivateHintBrandScope::new(private_access_owner(brand_owner, declaring_class_id));
    let has_declaring_brand = if is_static != 0 {
        private_evaluation_brand_matches(obj, brand_owner, declaring_class_id)
            .unwrap_or_else(|| static_template_brand(obj, declaring_class_id))
    } else {
        // Installed elements are authoritative for returned receivers carrying
        // more than one evaluation's private elements.
        private_instance_element_is_present(
            obj,
            declaring_class_id,
            field_name_ptr,
            field_name_len,
            kind,
        )
    };
    if !has_declaring_brand {
        return false_value;
    }
    if is_static != 0 && kind == 0 {
        let name = interned.unwrap_or("");
        if !static_private_field_key(declaring_class_id, name).is_present(obj_root.get_nanbox_f64())
        {
            return false_value;
        }
    }
    drop(owner_scope);
    if is_static == 0 {
        unsafe {
            evaluated_private_learn(
                obj_root.get_nanbox_f64(),
                brand_owner_root.get_nanbox_f64(),
                declaring_class_id,
                field_name_bytes,
                kind == 0,
            )
        };
    }

    true_value
}

/// Throw a `TypeError` with `msg` through Perry's exception machinery so a
/// surrounding `try { ... } catch (e) { ... }` catches it. Diverges.
fn throw_private_type_error(msg: &str) -> ! {
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_string_ptr(crate::string::js_string_from_bytes(
        msg.as_ptr(),
        msg.len() as u32,
    ));
    let err = s.with_mut_ptr::<crate::StringHeader, _>(crate::error::CoreError::type_error);
    let v = err;
    crate::exception::throw_core(v)
}

#[cfg(test)]
pub(crate) fn test_push_catch_private_hint(marker: u32, mark: usize) {
    PRIVATE_MEMBER_ACCESS_HINTS.with(|hints| {
        hints.borrow_mut().push(
            mark,
            PrivateMemberAccessHint {
                class_id: marker,
                name: intern_private_name(format!("catch-savepoint-{marker}").as_bytes()).unwrap(),
                kind: 0,
                is_static: false,
                is_write: true,
                brand_owner: None,
            },
        );
    });
}

#[cfg(test)]
mod instance_ancestor_evaluation_brand_tests {
    use super::*;

    unsafe fn class_object(cid: u32) -> f64 {
        let class = crate::object::js_object_alloc(cid, 0);
        crate::object::class_registry::js_object_mark_class(class as i64);
        crate::value::js_nanbox_pointer(class as i64)
    }

    unsafe fn pin_parent(class: f64, parent: f64) {
        let key = super::super::super::class_registry::parent_static::CLASS_OBJECT_PARENT_KEY;
        let key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
        let class = JSValue::from_bits(class.to_bits()).as_pointer::<ObjectHeader>();
        js_object_set_field_by_name(class as *mut ObjectHeader, key, parent);
    }

    /// #11127/#11131: `new E()` stamps E's evaluation, yet a method of the
    /// ancestor S must find S's evaluation on the instance through E's pinned
    /// parent. A class object keeps the exact comparison: static private
    /// elements are not inherited.
    #[test]
    fn instance_brand_resolves_through_pinned_ancestor_evaluations() {
        unsafe {
            const CID_S: u32 = 62_511;
            const CID_E: u32 = 62_512;
            const CID_F: u32 = 62_513;
            const CID_OTHER: u32 = 62_514;
            let s = class_object(CID_S);
            let e = class_object(CID_E);
            let f = class_object(CID_F);
            pin_parent(e, s);
            pin_parent(f, e);

            let instance = crate::object::js_object_alloc(CID_F, 0);
            stamp_private_evaluation_brand(instance, f);
            let instance = crate::value::js_nanbox_pointer(instance as i64);

            assert_eq!(private_evaluation_brand(instance, CID_F), Some(f.to_bits()));
            assert_eq!(private_evaluation_brand(instance, CID_E), Some(e.to_bits()));
            assert_eq!(private_evaluation_brand(instance, CID_S), Some(s.to_bits()));
            assert_eq!(private_evaluation_brand(instance, CID_OTHER), None);

            assert_eq!(private_evaluation_brand(f, CID_F), Some(f.to_bits()));
            assert_eq!(private_evaluation_brand(f, CID_S), None);
        }
    }
}

// Generator continuations execute after method dispatch has popped its lexical
// brand. Capture that environment at creation, with the receiver fallback used
// by directly compiled method calls. The existing stack scanner and exception
// savepoints root and unwind restored environments.
#[unsafe(no_mangle)]
pub extern "C" fn js_private_lexical_brand_capture(receiver: f64, is_static: i32) -> f64 {
    // Static dispatch keeps its lexical owner separately from explicit this.
    // Prefer it only for static members: an instance generator created from a
    // static method must retain the instance method's own lexical environment.
    if is_static != 0
        && let Some(owner) = super::super::static_private_owner_current()
    {
        return owner;
    }
    PRIVATE_LEXICAL_BRAND_STACK
        .with(|stack| stack.borrow().last().copied())
        // `undefined`, and the entry of a caller: the receiver answers.
        .filter(|&[brand, own, _]| {
            brand != crate::value::TAG_UNDEFINED
                && (own == 0
                    || own == receiver.to_bits()
                    || private_evaluation_brand_value(receiver).is_none())
        })
        .map(|[brand, ..]| f64::from_bits(brand))
        .or_else(|| private_evaluation_brand_value(receiver))
        .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// Compiled code (a generator continuation's prologue) opens the lexical
/// environment for its whole body; the entry belongs to the caller's frame
/// (`caller_frame_mark`), which pops it in a `finally`.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn js_private_lexical_brand_push(brand: f64, this: f64) -> f64 {
    let mark = crate::exception::caller_frame_mark();
    push_lexical_brand(mark, brand, [this.to_bits(), ENTERED_OUTER]);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_private_lexical_brand_pop() -> f64 {
    private_lexical_brand_pop();
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PRIVATE_LEXICAL_CAPTURE: extern "C" fn(f64, i32) -> f64 =
    js_private_lexical_brand_capture;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PRIVATE_LEXICAL_PUSH: extern "C" fn(f64, f64) -> f64 = js_private_lexical_brand_push;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PRIVATE_LEXICAL_POP: extern "C" fn() -> f64 = js_private_lexical_brand_pop;

#[cfg(test)]
mod repeated_evaluation_tests {
    use super::*;

    unsafe fn class_object(cid: u32) -> f64 {
        let class = crate::object::js_object_alloc(cid, 0);
        crate::object::class_registry::js_object_mark_class(class as i64);
        crate::value::js_nanbox_pointer(class as i64)
    }

    extern "C" fn super_owner_probe(_this: f64) -> f64 {
        current_private_lexical_brand_value(62_537).unwrap_or(0.0)
    }

    extern "C" fn root_owner_probe(_this: f64) -> f64 {
        0.0
    }

    #[test]
    fn repeated_evaluation_super_uses_pinned_parent_owner() {
        unsafe {
            const CID: u32 = 62_537;
            const ROOT: u32 = 62_538;
            crate::object::js_register_class_parent(CID, ROOT);
            for (cid, method) in [
                (CID, super_owner_probe as *const u8),
                (ROOT, root_owner_probe as *const u8),
            ] {
                crate::object::js_register_class_method(
                    cid as i64,
                    b"owner".as_ptr(),
                    5,
                    method as i64,
                    0,
                    0,
                    0,
                );
            }
            let scope = crate::gc::RuntimeHandleScope::new();
            let a = scope.root_nanbox_f64(class_object(CID));
            let b = scope.root_nanbox_f64(class_object(CID));
            let parent_key =
                super::super::super::class_registry::parent_static::CLASS_OBJECT_PARENT_KEY;
            let key =
                crate::string::js_string_from_bytes(parent_key.as_ptr(), parent_key.len() as u32);
            js_object_set_field_by_name(
                JSValue::from_bits(b.get_nanbox_f64().to_bits()).as_pointer::<ObjectHeader>()
                    as *mut ObjectHeader,
                key,
                a.get_nanbox_f64(),
            );
            let object = scope.root_raw_mut_ptr(crate::object::js_object_alloc(CID, 0));
            object.with_mut_ptr::<ObjectHeader, _>(|object| {
                stamp_private_evaluation_brand(object, b.get_nanbox_f64())
            });
            // The method retains B's actual home independently of `this`.
            let owner =
                JSValue::from_bits(b.get_nanbox_f64().to_bits()).as_pointer::<ObjectHeader>();
            let home = scope.root_nanbox_f64(f64::from_bits(
                super::super::class_object_props::class_object_prototype_value(owner).bits(),
            ));
            let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(
                crate::string::js_string_from_bytes(b"owner".as_ptr(), 5) as i64,
            ));
            let result = object.with_mut_ptr::<ObjectHeader, _>(|object| {
                crate::object::js_object_super_call(
                    home.get_nanbox_f64(),
                    key.get_nanbox_f64(),
                    crate::value::js_nanbox_pointer(object as i64),
                    std::ptr::null(),
                    0,
                )
            });
            assert_eq!(
                result.to_bits(),
                a.get_nanbox_f64().to_bits(),
                "super must use its exact pinned parent evaluation"
            );
        }
    }

    #[test]
    fn repeated_evaluations_use_distinct_private_names_and_brands() {
        unsafe {
            let a = class_object(62_531);
            let b = class_object(62_531);
            private_lexical_brand_push(a);
            let first = private_storage_key(62_531, None, None, "#v");
            let first_brand =
                private_brand_id(62_531, private_storage_evaluation_id(62_531, None, None));
            private_lexical_brand_pop();
            private_lexical_brand_push(b);
            let second = private_storage_key(62_531, None, None, "#v");
            let second_brand =
                private_brand_id(62_531, private_storage_evaluation_id(62_531, None, None));
            private_lexical_brand_pop();
            assert_ne!(
                first.spelling, second.spelling,
                "each evaluation creates a fresh private name"
            );
            assert_ne!(first_brand, second_brand, "and a brand of its own");
            assert_ne!(
                first_brand,
                u64::from(62_531u32),
                "neither is the shared class's"
            );
        }
    }

    /// A receiver built by a later evaluation lists the field under that
    /// evaluation's name and lacks the template name a compiled read asks for.
    /// The read entries must not take that for an absent property.
    #[test]
    fn the_read_entries_answer_a_field_stored_under_its_evaluation() {
        unsafe {
            const CID: u32 = 62_534;
            let scope = crate::gc::RuntimeHandleScope::new();
            let class = scope.root_nanbox_f64(class_object(CID));
            let object = scope.root_raw_mut_ptr(crate::object::js_object_alloc_class_with_keys(
                CID,
                0,
                1,
                c"x".as_ptr().cast(),
                2,
            ));
            object.with_mut_ptr::<ObjectHeader, _>(|object| {
                stamp_private_evaluation_brand(object, class.get_nanbox_f64())
            });
            let field =
                scope.root_string_ptr(crate::string::js_string_from_bytes(b"#v".as_ptr(), 2));
            private_lexical_brand_push(class.get_nanbox_f64());
            object.with_mut_ptr::<ObjectHeader, _>(|object| {
                field.with_mut_ptr::<crate::StringHeader, _>(|field| {
                    js_private_field_add(
                        crate::value::js_nanbox_pointer(object as i64),
                        CID,
                        crate::value::js_nanbox_string(field as i64),
                        7.0,
                    )
                })
            });
            // The chain ends at the receiver, so an absent key is proven absent.
            object.with_mut_ptr::<ObjectHeader, _>(|object| {
                crate::object::js_object_set_prototype_of(
                    crate::value::js_nanbox_pointer(object as i64),
                    f64::from_bits(crate::value::TAG_NULL),
                )
            });
            let absent = crate::string::property_atom_from_bytes(b"noSuchKey");
            let _held_absent = scope.root_string_ptr(absent);
            let request = format!("#<perry:private-value:{CID}:#v>");
            let atom = crate::string::property_atom_from_bytes(request.as_bytes());
            let _held = scope.root_string_ptr(atom);
            let read = |object: *mut ObjectHeader| {
                crate::object::field_get_set::js_object_get_field_slow(object as i64, atom)
            };
            let keyed = |object: *mut ObjectHeader| {
                crate::object::field_get_set::js_object_get_keyed_slow(
                    crate::value::js_nanbox_pointer(object as i64),
                    crate::value::js_nanbox_string(atom as i64),
                    0,
                    0,
                )
            };
            assert_eq!(object.with_mut_ptr(read), 7.0);
            assert_eq!(object.with_mut_ptr(keyed), 7.0);
            let found = object.with_mut_ptr::<ObjectHeader, _>(|object| {
                use crate::object::layout_probe::lookup::{Key, Own, find};
                matches!(find(object, Key::of_atom(atom)), Own::Other)
            });
            assert!(found, "a request is no key, so the lookup declines it");
            // A method can have this public name, and no layout lists methods.
            let hash_name = crate::string::property_atom_from_bytes(b"#m");
            let _held_hash_name = scope.root_string_ptr(hash_name);
            let declined = object.with_mut_ptr::<ObjectHeader, _>(|object| {
                use crate::object::layout_probe::lookup::{Key, Own, find};
                matches!(find(object, Key::of_atom(hash_name)), Own::Other)
            });
            assert!(declined, "the complete read decides a missing key with `#`");
            let proven = object.with_mut_ptr::<ObjectHeader, _>(|object| {
                use crate::object::layout_probe::lookup::{Key, Own, find};
                matches!(find(object, Key::of_atom(absent)), Own::Absent)
            });
            assert!(proven, "the lookup proves another missing key absent");
            private_lexical_brand_pop();
        }
    }

    #[test]
    fn repeated_evaluation_field_values_do_not_alias() {
        unsafe {
            const CID: u32 = 62_533;
            let scope = crate::gc::RuntimeHandleScope::new();
            let a = scope.root_nanbox_f64(class_object(CID));
            let b = scope.root_nanbox_f64(class_object(CID));
            let layout = format!("#<perry:private-value:{CID}:#v>\0");
            let object = scope.root_raw_mut_ptr(crate::object::js_object_alloc_class_with_keys(
                CID,
                0,
                1,
                layout.as_ptr(),
                layout.len() as u32,
            ));
            let parent_key =
                super::super::super::class_registry::parent_static::CLASS_OBJECT_PARENT_KEY;
            let parent_key =
                crate::string::js_string_from_bytes(parent_key.as_ptr(), parent_key.len() as u32);
            js_object_set_field_by_name(
                JSValue::from_bits(b.get_nanbox_f64().to_bits()).as_pointer::<ObjectHeader>()
                    as *mut ObjectHeader,
                parent_key,
                a.get_nanbox_f64(),
            );
            object.with_mut_ptr::<ObjectHeader, _>(|object| {
                stamp_private_evaluation_brand(object, b.get_nanbox_f64())
            });

            let field =
                scope.root_string_ptr(crate::string::js_string_from_bytes(b"#v".as_ptr(), 2));
            let request = format!("#<perry:private-value:{CID}:#v>");
            let request = scope.root_string_ptr(crate::string::js_string_from_bytes(
                request.as_ptr(),
                request.len() as u32,
            ));
            // Every call below receives the handles' CURRENT pointers via
            // with_mut_ptr: js_private_field_add / js_private_guard are
            // self-rooting runtime entry points, and
            // private_evaluation_field_{get,set} root their receiver before
            // they allocate, so no pointer is held across a collection here.
            let field_get = || {
                object.with_mut_ptr::<ObjectHeader, _>(|object| {
                    request.with_mut_ptr::<crate::StringHeader, _>(|request| {
                        private_evaluation_field_get(object, request)
                    })
                })
            };
            for (brand, value) in [(a.get_nanbox_f64(), 11.0), (b.get_nanbox_f64(), 22.0)] {
                private_lexical_brand_push(brand);
                object.with_mut_ptr::<ObjectHeader, _>(|object| {
                    field.with_mut_ptr::<crate::StringHeader, _>(|field| {
                        js_private_field_add(
                            crate::value::js_nanbox_pointer(object as i64),
                            CID,
                            crate::value::js_nanbox_string(field as i64),
                            value,
                        )
                    })
                });
                private_lexical_brand_pop();
            }
            private_lexical_brand_push(a.get_nanbox_f64());
            assert_eq!(field_get(), Some(11.0));
            assert!(object.with_mut_ptr::<ObjectHeader, _>(|object| {
                request.with_mut_ptr::<crate::StringHeader, _>(|request| {
                    private_evaluation_field_set(object, request, 33.0)
                })
            }));
            private_lexical_brand_pop();
            private_lexical_brand_push(b.get_nanbox_f64());
            assert_eq!(field_get(), Some(22.0));
            private_lexical_brand_pop();
            private_lexical_brand_push(a.get_nanbox_f64());
            assert_eq!(field_get(), Some(33.0));
            private_lexical_brand_pop();
            // A direct static call has no lexical stack entry. Its guard's
            // owner must survive until the field read, rather than selecting
            // the receiver's most-derived evaluation again.
            let depth = private_member_access_hints_depth();
            object.with_mut_ptr::<ObjectHeader, _>(|object| {
                js_private_guard(
                    crate::value::js_nanbox_pointer(object as i64),
                    a.get_nanbox_f64(),
                    CID,
                    b"#v".as_ptr(),
                    2,
                    0,
                    0,
                )
            });
            assert_eq!(field_get(), Some(33.0));
            assert_eq!(private_member_access_hints_depth(), depth);

            // Generic assignment must consume the guard's owner hint too.
            for value in [44.0, 55.0, 66.0] {
                // Re-read the object for each call: js_private_guard may
                // collect, so a receiver bound before it would be stale.
                object.with_mut_ptr::<ObjectHeader, _>(|object| {
                    js_private_guard(
                        crate::value::js_nanbox_pointer(object as i64),
                        a.get_nanbox_f64(),
                        CID,
                        b"#v".as_ptr(),
                        2,
                        0,
                        1,
                    )
                });
                assert_eq!(private_member_access_hints_depth(), depth + 1);
                object.with_mut_ptr::<ObjectHeader, _>(|object| {
                    request.with_mut_ptr::<crate::StringHeader, _>(|request| {
                        let receiver = crate::value::js_nanbox_pointer(object as i64);
                        crate::proxy::js_put_value_set(
                            receiver,
                            crate::value::js_nanbox_string(request as i64),
                            value,
                            receiver,
                            1,
                        )
                    })
                });
                assert_eq!(
                    private_member_access_hints_depth(),
                    depth,
                    "PutValue must consume a private field write hint"
                );
                private_lexical_brand_push(a.get_nanbox_f64());
                assert_eq!(field_get(), Some(value));
                private_lexical_brand_pop();
            }
        }
    }

    /// A plain function nested in a class body reads a static private
    /// through a variable holding the class object (`self.#s`, `this` of a
    /// static block), called with an unrelated or absent `this`: no
    /// lexical evaluation evidence exists, and the template check must accept
    /// the declaring class object (it only accepted the template ref before).
    #[test]
    fn static_template_brand_accepts_the_declaring_class_object() {
        unsafe {
            let a = class_object(62_533);
            let other = class_object(62_534);
            assert!(static_template_brand(a, 62_533));
            assert!(
                !static_template_brand(other, 62_533),
                "another template is not the class"
            );
            let plain =
                crate::value::js_nanbox_pointer(crate::object::js_object_alloc(62_533, 0) as i64);
            assert!(
                !static_template_brand(plain, 62_533),
                "an instance is not the constructor"
            );
            assert_eq!(
                private_evaluation_brand_matches(
                    a,
                    f64::from_bits(crate::value::TAG_UNDEFINED),
                    62_533
                ),
                None,
                "an absent `this` carries no evaluation evidence"
            );
        }
    }

    #[test]
    fn repeated_evaluation_ancestor_brand_matches_by_identity() {
        unsafe {
            let a = class_object(62_532);
            let b = class_object(62_532);
            let key = super::super::super::class_registry::parent_static::CLASS_OBJECT_PARENT_KEY;
            let key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
            let object = JSValue::from_bits(b.to_bits()).as_pointer::<ObjectHeader>();
            js_object_set_field_by_name(object as *mut ObjectHeader, key, a);
            let instance = crate::object::js_object_alloc(62_532, 0);
            stamp_private_evaluation_brand(instance, b);
            let instance = crate::value::js_nanbox_pointer(instance as i64);
            private_lexical_brand_push(a);
            let matches = private_evaluation_brand_matches(instance, a, 62_532);
            private_lexical_brand_pop();
            assert_eq!(matches, Some(true));
            assert_eq!(private_evaluation_brand_matches(b, a, 62_532), Some(false));
        }
    }

    /// A direct call of a compiled body pushes no entry: on an instance of
    /// another evaluation, that instance answers, not the caller's entry.
    #[test]
    fn a_direct_body_belongs_to_the_evaluation_of_its_receiver() {
        const CID: u32 = 62_538;
        unsafe {
            let (a, b) = (class_object(CID), class_object(CID));
            let instance = |class| {
                let object = crate::object::js_object_alloc(CID, 0);
                stamp_private_evaluation_brand(object, class);
                crate::value::js_nanbox_pointer(object as i64)
            };
            let (of_a, of_b) = (instance(a), instance(b));
            let unknown = f64::from_bits(crate::value::TAG_UNDEFINED);
            private_lexical_brand_push_for(crate::exception::frame_mark(), a, of_a);
            let running = |this| running_evaluation_value(CID, this).map(f64::to_bits);
            assert_eq!(running(of_a), Some(a.to_bits()));
            assert_eq!(running(unknown), Some(a.to_bits()));
            assert_eq!(running(of_b), None);
            assert_eq!(private_access_owner(of_b, CID), Some(b.to_bits()));
            // Only then may a call through a function object push none either.
            assert!(receiver_answers_without_entry(of_b));
            assert!(!receiver_answers_without_entry(of_a));
            private_lexical_brand_pop();
            assert!(receiver_answers_without_entry(of_a));
            private_lexical_brand_push(a);
            assert!(
                !receiver_answers_without_entry(of_b),
                "no receiver recorded"
            );
            private_lexical_brand_pop();
        }
    }

    /// The first body after an entry is the one it was pushed for; a later one
    /// on the same receiver was called directly and answers by the receiver.
    #[test]
    fn a_second_body_on_a_borrowed_receiver_hides_the_entry_of_the_first() {
        const CID: u32 = 62_541;
        unsafe {
            let (a, b) = (class_object(CID), class_object(CID));
            let instance = |class| {
                let object = crate::object::js_object_alloc(CID, 0);
                stamp_private_birth_evaluation_brand(object, class);
                crate::value::js_nanbox_pointer(object as i64)
            };
            let (of_a, of_b) = (instance(a), instance(b));
            assert!(is_built_by_evaluation(of_a, a) && is_built_by_evaluation(of_b, b));
            assert!(!is_built_by_evaluation(of_a, b) && !is_built_by_evaluation(a, a));

            TEMPLATE_EVALUATED_AGAIN.store(true, std::sync::atomic::Ordering::Relaxed);
            let borrowed = || PERRY_BORROWED_RECEIVER.load(std::sync::atomic::Ordering::Relaxed);
            note_borrowed_receiver(of_a, a);
            assert_eq!(borrowed(), 0, "a member of its own evaluation");
            note_borrowed_receiver(of_b, a);
            assert_eq!(borrowed(), 1);

            let running = |this| running_evaluation_value(CID, this).map(f64::to_bits);
            private_lexical_brand_push_for(crate::exception::frame_mark(), a, of_b);
            assert_eq!(js_direct_body_enter(of_b, 0), 0, "the borrowed body itself");
            assert_eq!(js_direct_body_enter(of_a, 0), 0, "another receiver");
            assert_eq!(js_direct_body_enter(of_b, 1), 0, "a private member");
            assert_eq!(running(of_b), Some(a.to_bits()));
            let entered = js_direct_body_enter(of_b, 0);
            assert_ne!(entered, 0);
            assert_eq!(js_direct_body_enter(of_b, 0), 0, "its second activation");
            assert_eq!(running(of_b), None);
            js_direct_body_leave(entered);
            assert_eq!(running(of_b), Some(a.to_bits()));
            private_lexical_brand_pop();
        }
    }

    /// Entries for the classes around a body do not hide the entry that the call
    /// of that body pushed in the frame below, and no other one.
    #[test]
    fn an_outer_entry_leads_to_the_own_entry_of_its_body() {
        const OUTER: u32 = 62_543;
        const NESTED: u32 = 62_544;
        unsafe {
            let (outer, nested) = (class_object(OUTER), class_object(NESTED));
            let receiver = |cid| {
                let object = crate::object::js_object_alloc(cid, 0);
                crate::value::js_nanbox_pointer(object as i64)
            };
            let (this, other) = (receiver(NESTED), receiver(NESTED));
            let mark = crate::exception::frame_mark();
            let running = |cid| current_private_lexical_brand(cid);
            private_lexical_brand_push_for(mark, nested, this);
            push_lexical_brand(mark - 64, outer, [this.to_bits(), ENTERED_OUTER]);
            assert_eq!(running(OUTER), Some(outer.to_bits()));
            assert_eq!(running(NESTED), Some(nested.to_bits()));
            assert!(sole_lexical_brand().is_none());
            private_lexical_brand_pop();
            push_lexical_brand(mark - 64, outer, [other.to_bits(), ENTERED_OUTER]);
            assert_eq!(running(NESTED), None, "the entry of a caller");
            private_lexical_brand_pop();
            private_lexical_brand_pop();
        }
    }

    /// The static owner is of a static body: a member that runs on an instance
    /// is another body, called inside it.
    #[test]
    fn a_static_owner_does_not_answer_for_an_instance() {
        const CID: u32 = 62_542;
        let class = unsafe { class_object(CID) };
        let object = crate::object::js_object_alloc(CID, 0);
        let instance = crate::value::js_nanbox_pointer(object as i64);
        crate::object::static_private_owner_push(class);
        let owner = |this| crate::object::static_private_owner_for(this, CID).map(f64::to_bits);
        assert_eq!(owner(instance), None);
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        assert_eq!(owner(undefined), Some(class.to_bits()));
        crate::object::static_private_owner_pop();
    }

    /// A nested class's body pushes an entry for each class around it, and a
    /// name resolves by its class.
    #[test]
    fn the_entries_of_one_frame_name_several_classes() {
        const OUTER: u32 = 62_539;
        const MIDDLE: u32 = 62_540;
        unsafe {
            let (outer, middle) = (class_object(OUTER), class_object(MIDDLE));
            let mark = crate::exception::frame_mark();
            private_lexical_brand_push_at(mark, outer);
            private_lexical_brand_push_at(mark, middle);
            let running = |cid| current_private_lexical_brand(cid);
            assert_eq!(running(OUTER), Some(outer.to_bits()));
            assert_eq!(running(MIDDLE), Some(middle.to_bits()));
            private_lexical_brand_push_at(mark - 64, f64::from_bits(crate::value::TAG_UNDEFINED));
            assert_eq!(running(OUTER), None, "an entry of a callee hides them");
            for _ in 0..3 {
                private_lexical_brand_pop();
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn test_pending_private_access_owner() -> Option<u64> {
    PRIVATE_MEMBER_ACCESS_HINTS
        .with(|hints| hints.borrow().last().and_then(|hint| hint.brand_owner))
}

fn scan_private_member_access_hint_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    PRIVATE_MEMBER_ACCESS_HINTS.with(|hints| {
        for hint in hints.borrow_mut().iter_mut() {
            if let Some(owner) = hint.brand_owner.as_mut() {
                visitor.visit_nanbox_u64_slot(owner);
            }
        }
    });
}
