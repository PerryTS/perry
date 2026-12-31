use super::colors::{special, styled};
use super::*;

#[cfg(test)]
static TEST_BOXED_PRIMITIVE_ALLOCATIONS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

const CLASS_ID_BOXED_NUMBER: u32 = 0xFFFF_00D0;
const CLASS_ID_BOXED_STRING: u32 = 0xFFFF_00D1;
const CLASS_ID_BOXED_BOOLEAN: u32 = 0xFFFF_00D2;
const CLASS_ID_BOXED_BIGINT: u32 = 0xFFFF_00D3;
const CLASS_ID_BOXED_SYMBOL: u32 = 0xFFFF_00D4;

/// What Node prints beside the type of a wrapper: the class it is an instance
/// of, `None` without a prototype, and its `Symbol.toStringTag`.
struct WrapperName {
    primitive: &'static str,
    constructor: Option<String>,
    tag: Option<String>,
}

impl WrapperName {
    /// A tag getter can run and move the object.
    unsafe fn read(obj_ptr: &mut *const crate::object::ObjectHeader) -> Option<Self> {
        boxed_primitive_payload_for_object(*obj_ptr)?;
        let primitive = std::str::from_utf8(boxed_constructor_name((**obj_ptr).class_id)?).ok()?;
        let scope = crate::gc::RuntimeHandleScope::new();
        let object = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(*obj_ptr as i64));
        let constructor = if crate::object::shapes::cell_prototype_is_null(*obj_ptr as usize) {
            None
        } else {
            let prototype = crate::object::js_object_get_prototype_of(object.get_nanbox_f64());
            let name = if is_intrinsic_prototype(prototype, primitive) {
                None
            } else {
                crate::object::property_ops::put_value::inherited_constructor_name(prototype)
            };
            Some(name.unwrap_or_else(|| primitive.to_string()))
        };
        *obj_ptr = crate::value::js_nanbox_get_pointer(object.get_nanbox_f64()) as *const _;
        let tag = super::tag::shown_tag(obj_ptr).filter(|tag| constructor.as_ref() != Some(tag));
        Some(WrapperName {
            primitive,
            constructor,
            tag,
        })
    }

    fn base(&self, text: &str) -> String {
        let class = match self.constructor.as_deref() {
            None => " (null prototype)".to_string(),
            Some(name) if name == self.primitive => String::new(),
            Some(name) => format!(" ({name})"),
        };
        let tag = self.tag.as_ref().map(|tag| format!(" [{tag}]"));
        let tag = tag.unwrap_or_default();
        format!("[{}{class}: {text}]{tag}", self.primitive)
    }

    fn past_depth(&self) -> String {
        match (self.constructor.as_deref(), self.tag.as_deref()) {
            (None, None) => format!("[{}: null prototype]", self.primitive),
            (None, Some(tag)) => format!("[{}: null prototype] [{tag}]", self.primitive),
            (Some(name), None) => format!("[{name}]"),
            (Some(name), Some(tag)) => format!("[{}]", super::tag::prefix(name, tag)),
        }
    }
}

/// Whether `prototype` is the realm's own prototype of the wrapper `primitive`:
/// Node names a `String`, `Number` or `Boolean` by the realm, whatever the
/// prototype's `constructor` is now.
fn is_intrinsic_prototype(prototype: f64, primitive: &str) -> bool {
    crate::object::BuiltinConstructorIdentity::for_name(primitive).is_some_and(|identity| {
        let intrinsic = crate::array::intrinsic_prototype_addr_if_bound(identity);
        intrinsic != 0 && crate::value::js_nanbox_get_pointer(prototype) as usize == intrinsic
    })
}

/// `util.inspect`'s text of a wrapper without its own keys.
pub(super) unsafe fn boxed_primitive_base_for_object(
    obj_ptr: &mut *const crate::object::ObjectHeader,
) -> Option<String> {
    let name = WrapperName::read(obj_ptr)?;
    Some(name.base(&boxed_primitive_text(*obj_ptr)?))
}

unsafe fn boxed_primitive_text(obj_ptr: *const crate::object::ObjectHeader) -> Option<String> {
    let (class_id, payload) = boxed_primitive_payload_for_object(obj_ptr)?;
    match class_id {
        CLASS_ID_BOXED_STRING => {
            let s = super::jsvalue_string_wtf8(payload).unwrap_or_default();
            let (shown, more) = super::array_layout::shown_text(&s);
            Some(super::array_layout::quote_inspect_wtf8(&shown) + &more)
        }
        CLASS_ID_BOXED_NUMBER => Some(format_util_number(payload)),
        CLASS_ID_BOXED_BOOLEAN => {
            let value = crate::value::JSValue::from_bits(payload.to_bits());
            Some((value.is_bool() && value.as_bool()).to_string())
        }
        CLASS_ID_BOXED_SYMBOL | CLASS_ID_BOXED_BIGINT => {
            // The caller holds `obj_ptr` raw, and rendering can allocate.
            let _no_move = crate::gc::GcSuppressScope::new();
            let _plain = InspectSettingsGuard::new(InspectSettings {
                colors: false,
                ..inspect_settings()
            });
            Some(super::format_jsvalue(payload, 1))
        }
        _ => None,
    }
}

/// `base`, the text of a wrapper, in the colour of the primitive it holds.
pub(super) fn styled_base(base: &str) -> String {
    let flavour = match base.split([':', ']', ' ']).next() {
        Some("[String") => "string",
        Some("[Number") => "number",
        Some("[Boolean") => "boolean",
        Some("[BigInt") => "bigint",
        _ => "symbol",
    };
    styled(base, flavour)
}

/// Whether `object` has a symbol key that prints: any under `showHidden`.
pub(super) unsafe fn has_shown_symbol(object: &crate::gc::RuntimeHandle<'_>) -> bool {
    let show_hidden = inspect_settings().show_hidden;
    let symbols = crate::symbol::js_object_get_own_property_symbols(object.get_nanbox_f64());
    let symbols = symbols as *const crate::array::ArrayHeader;
    let addr = crate::value::js_nanbox_get_pointer(object.get_nanbox_f64()) as usize;
    (0..crate::array::js_array_length(symbols)).any(|i| {
        let symbol = crate::array::js_array_get_f64(symbols, i);
        let symbol = crate::value::js_nanbox_get_pointer(symbol) as usize;
        show_hidden || crate::symbol::symbol_property_is_enumerable(addr, symbol)
    })
}

/// A wrapper past the depth limit: its base when it has no own key to hide,
/// else its class alone.
pub(super) unsafe fn boxed_primitive_past_depth(
    mut obj_ptr: *const crate::object::ObjectHeader,
) -> Option<String> {
    let name = WrapperName::read(&mut obj_ptr)?;
    let base = name.base(&boxed_primitive_text(obj_ptr)?);
    let chars = boxed_string_char_index_count(obj_ptr);
    let show_hidden = inspect_settings().show_hidden;
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj_ptr as i64));
    let keys = crate::object::js_object_keys_value(object.get_nanbox_f64());
    // A string's own `length` is hidden, and the only such key counted here.
    let has_key = crate::array::js_array_length(keys) as usize > chars.unwrap_or(0)
        || (show_hidden && chars.is_some());
    if has_key || has_shown_symbol(&object) {
        return Some(special(name.past_depth()));
    }
    Some(styled_base(&base))
}

/// For a boxed `String` wrapper (`new String("abc")`), the integer-index own
/// properties `"0".."len-1"` mirror the underlying characters. Node's
/// `util.inspect` treats those as the wrapped primitive (shown via the
/// `[String: '…']` base) and never lists them in the `{ … }` body — only extra
/// own keys appear there. Returns the wrapped string's length for a boxed
/// String, otherwise `None`.
///
/// The count is in UTF-16 code units, NOT Unicode scalar values: the index
/// properties span `0..js_string_length` (`utf16_len`), so a non-BMP char
/// (e.g. an emoji, two UTF-16 units) occupies two indices. Counting `.chars()` would under-count
/// and leak a trailing index (e.g. `new String("a😀b")` → `{ 3: 'b' }`).
pub(super) unsafe fn boxed_string_char_index_count(
    obj_ptr: *const crate::object::ObjectHeader,
) -> Option<usize> {
    let (class_id, payload) = boxed_primitive_payload_for_object(obj_ptr)?;
    if class_id != CLASS_ID_BOXED_STRING {
        return None;
    }
    Some(
        jsvalue_string_content(payload)
            .unwrap_or_default()
            .encode_utf16()
            .count(),
    )
}

unsafe fn boxed_primitive_payload_for_object(
    obj_ptr: *const crate::object::ObjectHeader,
) -> Option<(u32, f64)> {
    if !crate::value::addr_class::is_plausible_heap_addr(obj_ptr as usize) {
        return None;
    }
    let class_id = (*obj_ptr).class_id;
    if !matches!(
        class_id,
        CLASS_ID_BOXED_NUMBER
            | CLASS_ID_BOXED_STRING
            | CLASS_ID_BOXED_BOOLEAN
            | CLASS_ID_BOXED_BIGINT
            | CLASS_ID_BOXED_SYMBOL
    ) {
        return None;
    }
    // A1_UNPROVEN: record-first: boxed primitive layout word (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj_ptr as *mut _));
    let payload = if meta.is_null() {
        crate::object::js_object_get_field_f64(obj_ptr, 0)
    } else {
        f64::from_bits((*meta).boxed_primitive)
    };
    Some((class_id, payload))
}

#[cfg(test)]
pub(crate) fn test_boxed_primitive_allocation_count() -> usize {
    TEST_BOXED_PRIMITIVE_ALLOCATIONS.load(std::sync::atomic::Ordering::Relaxed)
}

fn register_boxed_primitive_payload(obj: *mut crate::object::ObjectHeader, payload: f64) {
    if obj.is_null() {
        return;
    }
    // Existing callers retain a raw owner across publication; the property
    // bag and spill funnels use this same no-move scope for internal stores.
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        // A1_UNPROVEN: register_boxed_primitive_payload(obj) parameter, no type test (record-first: the receiver layout word; kind-A/B question for S0f).
        let meta = crate::object::object_meta_ensure(
            crate::meta_obj_runtime_born!(obj),
            crate::object::MetaReason::BoxedPrimitive,
        );
        crate::gc::satb_pre_store(std::ptr::addr_of!((*meta).boxed_primitive));
        // GC_STORE_AUDIT(BARRIERED): private metadata child slot + exact barrier.
        (*meta).boxed_primitive = payload.to_bits();
        crate::gc::runtime_write_barrier_slot(
            meta as usize,
            &(*meta).boxed_primitive as *const _ as usize,
            payload.to_bits(),
        );
    }
    #[cfg(test)]
    TEST_BOXED_PRIMITIVE_ALLOCATIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn boxed_constructor_name(class_id: u32) -> Option<&'static [u8]> {
    match class_id {
        CLASS_ID_BOXED_NUMBER => Some(b"Number"),
        CLASS_ID_BOXED_STRING => Some(b"String"),
        CLASS_ID_BOXED_BOOLEAN => Some(b"Boolean"),
        CLASS_ID_BOXED_BIGINT => Some(b"BigInt"),
        CLASS_ID_BOXED_SYMBOL => Some(b"Symbol"),
        _ => None,
    }
}

fn attach_boxed_primitive_prototype(obj: *mut crate::object::ObjectHeader, class_id: u32) {
    if obj.is_null() {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_raw_mut_ptr(obj);
    let Some(name) = boxed_constructor_name(class_id) else {
        return;
    };
    let Ok(name) = std::str::from_utf8(name) else {
        return;
    };
    let proto = crate::object::builtin_prototype_value(name);
    let proto_value = crate::value::JSValue::from_bits(proto.to_bits());
    if proto_value.is_pointer() {
        obj_h.with_mut_ptr(|obj: *mut crate::object::ObjectHeader| {
            crate::object::prototype_chain::object_set_static_prototype(
                obj as usize,
                proto.to_bits(),
            )
        });
    }
}

fn install_string_wrapper_length(
    obj: *mut crate::object::ObjectHeader,
    string_ptr: *const crate::string::StringHeader,
) {
    if obj.is_null() || string_ptr.is_null() {
        return;
    }
    let len = crate::string::js_string_length(string_ptr) as f64;
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_raw_mut_ptr(obj);
    let key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
    obj_h.with_mut_ptr(|obj| crate::object::js_object_set_field_by_name(obj, key, len));
    obj_h.with_mut_ptr(|obj: *mut crate::object::ObjectHeader| {
        crate::object::set_builtin_property_attrs(
            obj as usize,
            "length".to_string(),
            crate::object::PropertyAttrs::new(false, false, false),
        )
    });
}

/// UTF-16 length of the primitive a `String` wrapper boxes, or `None` when
/// `addr` is not one. Two header reads and a side-table probe: no content
/// copy, no allocation, so a descriptor lookup can afford to ask.
pub(crate) fn boxed_string_wrapper_utf16_len(addr: usize) -> Option<u32> {
    unsafe {
        let header = crate::value::addr_class::try_read_gc_header(addr)?;
        if !crate::object_has_meta_word!(header.obj_type) {
            return None;
        }
        let obj_ptr = addr as *const crate::object::ObjectHeader;
        let (class_id, payload) = boxed_primitive_payload_for_object(obj_ptr)?;
        if class_id != CLASS_ID_BOXED_STRING {
            return None;
        }
        let str_ptr = crate::value::js_get_string_pointer_unified(payload)
            as *const crate::string::StringHeader;
        if str_ptr.is_null() {
            return None;
        }
        Some(crate::string::js_string_length(str_ptr))
    }
}

/// #3857: `JSON.stringify` of a boxed primitive wrapper (`new String("hi")`,
/// `new Number(5)`, `new Boolean(true)`, `Object(1n)`) serializes the
/// *underlying primitive*, not the wrapper object's (empty) own-property set.
///
/// Per ECMA-262 §25.5.2.2 step 4:
/// - Boolean: use [[BooleanData]] directly (stored payload).
/// - Number: call ToNumber(wrapper) — honours a custom `valueOf` on the object.
/// - String: call ToString(wrapper) — honours a custom `toString` on the object.
/// - BigInt: throws `TypeError` ("Do not know how to serialize a BigInt") —
///   some serializer paths (e.g. `write_replaced_scalar`) write raw BigInts as
///   plain strings rather than throwing, so we must reject here proactively.
/// - Symbol/non-wrapper: return `None`; callers continue with normal
///   scalar/object dispatch, which omits primitive Symbols but still handles
///   boxed Symbol objects through the object path.
#[inline]
pub(crate) fn boxed_primitive_json_value(value: f64) -> Option<f64> {
    let (class_id, payload) = boxed_primitive_payload(value)?;
    match class_id {
        CLASS_ID_BOXED_BOOLEAN => Some(payload),
        CLASS_ID_BOXED_BIGINT => {
            crate::collection_iter::throw_type_error("Do not know how to serialize a BigInt");
        }
        CLASS_ID_BOXED_NUMBER => {
            // ToNumber(wrapper): honours a custom `valueOf` on the instance.
            Some(js_number_coerce(value))
        }
        CLASS_ID_BOXED_STRING => {
            // ToString(wrapper): honours a custom `toString` on the instance.
            let s_ptr = crate::value::js_jsvalue_to_string(value);
            Some(f64::from_bits(
                crate::value::JSValue::string_ptr(s_ptr).bits(),
            ))
        }
        _ => None,
    }
}

#[inline]
pub(crate) fn boxed_primitive_payload(value: f64) -> Option<(u32, f64)> {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    let bits = value.to_bits();
    let ptr = if jv.is_pointer() {
        jv.as_pointer::<crate::object::ObjectHeader>() as *mut crate::object::ObjectHeader
    } else if (bits >> 48) == 0
        // A bare word is a wrapper only when the allocator owns it (#9675):
        // a positive subnormal number spells an address-shaped word
        // (`1e-310` is `0x1268_8b70_e62b`), and magnitude cannot tell the
        // two apart. `Number.prototype.toString` reaches here with exactly
        // that receiver once the dispatch tower has classified it a number.
        && unsafe {
            crate::value::addr_class::try_read_tracked_gc_header_of_type(bits as usize, crate::gc_object_type_pat!())
        }
        .is_some()
    {
        bits as *mut crate::object::ObjectHeader
    } else {
        return None;
    };
    // This is a defensive type-probe over arbitrary `f64` bits, so a candidate
    // that isn't a real heap object must be rejected *before* the `class_id`
    // read — otherwise a small subnormal double (e.g. raw bits `0x2800000207`)
    // that slips through the raw-pointer heuristic above is dereferenced as an
    // `ObjectHeader` and faults. `is_plausible_heap_addr` keeps the
    // small-handle floor (the fetch/Headers id-space lives below it and
    // `is_valid_obj_ptr`'s Linux `HEAP_MIN` of `0x1000` would otherwise let
    // those handles through) and additionally gates on the real heap range
    // (#4099).
    if !crate::value::addr_class::is_plausible_heap_addr(ptr as usize) {
        return None;
    }
    unsafe { boxed_primitive_payload_for_object(ptr) }
}

pub(crate) fn boxed_primitive_to_string_tag(value: f64) -> Option<&'static str> {
    let (class_id, _) = boxed_primitive_payload(value)?;
    match class_id {
        CLASS_ID_BOXED_NUMBER => Some("Number"),
        CLASS_ID_BOXED_STRING => Some("String"),
        CLASS_ID_BOXED_BOOLEAN => Some("Boolean"),
        CLASS_ID_BOXED_BIGINT => Some("BigInt"),
        CLASS_ID_BOXED_SYMBOL => Some("Symbol"),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_boxed_number_new(value: f64) -> f64 {
    let obj = crate::object::js_object_alloc(CLASS_ID_BOXED_NUMBER, 0);
    // `new Number()` (no args) is spec'd to box +0, not NaN, but `Number(undefined)`
    // is NaN, so detect the missing-arg sentinel first.
    let payload = if crate::value::JSValue::from_bits(value.to_bits()).is_undefined() {
        0.0
    } else {
        crate::builtins::js_number_from_value(value)
    };
    register_boxed_primitive_payload(obj, payload);
    attach_boxed_primitive_prototype(obj, CLASS_ID_BOXED_NUMBER);
    crate::value::js_nanbox_pointer(obj as i64)
}

/// Native construction already performed Number conversion and selected the
/// creation-realm prototype. Keep the current boxed payload and barrier, without
/// looking up a mutable global constructor or conflating absent/undefined args.
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_number_object(number: f64, prototype: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let prototype = scope.root_nanbox_f64(prototype);
    let object = scope.root_raw_mut_ptr(crate::object::js_object_alloc(CLASS_ID_BOXED_NUMBER, 0));
    object.with_mut_ptr(|p| register_boxed_primitive_payload(p, number));
    object.with_mut_ptr(|p: *mut crate::ObjectHeader| {
        crate::object::prototype_chain::object_set_static_prototype(
            p as usize,
            prototype.get_nanbox_u64(),
        )
    });
    object.with_mut_ptr(|p: *mut crate::ObjectHeader| crate::value::js_nanbox_pointer(p as i64))
}

/// Native Boolean birth (`new Boolean(x)` / `%Boolean.prototype%`) after
/// ToBoolean and the newTarget prototype Get; mirrors `native_number_object`.
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_boolean_object(value: bool, prototype: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let prototype = scope.root_nanbox_f64(prototype);
    let object = scope.root_raw_mut_ptr(crate::object::js_object_alloc(CLASS_ID_BOXED_BOOLEAN, 0));
    object.with_mut_ptr(|p| {
        register_boxed_primitive_payload(
            p,
            f64::from_bits(crate::value::JSValue::bool(value).bits()),
        )
    });
    object.with_mut_ptr(|p: *mut crate::ObjectHeader| {
        crate::object::prototype_chain::object_set_static_prototype(
            p as usize,
            prototype.get_nanbox_u64(),
        )
    });
    object.with_mut_ptr(|p: *mut crate::ObjectHeader| crate::value::js_nanbox_pointer(p as i64))
}

/// Native String birth after argument conversion and newTarget prototype Get.
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_string_object(payload: f64, prototype: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let payload = scope.root_nanbox_f64(payload);
    let prototype = scope.root_nanbox_f64(prototype);
    assert!(crate::value::JSValue::from_bits(payload.get_nanbox_u64()).is_any_string());
    let object = scope.root_raw_mut_ptr(crate::object::js_object_alloc(CLASS_ID_BOXED_STRING, 0));
    object.with_mut_ptr(|p| register_boxed_primitive_payload(p, payload.get_nanbox_f64()));
    let string = crate::value::js_get_string_pointer_unified(payload.get_nanbox_f64());
    object.with_mut_ptr(|p| install_string_wrapper_length(p, string as *const crate::StringHeader));
    object.with_mut_ptr(|p: *mut crate::ObjectHeader| {
        crate::object::prototype_chain::object_set_static_prototype(
            p as usize,
            prototype.get_nanbox_u64(),
        )
    });
    object.with_mut_ptr(|p: *mut crate::ObjectHeader| crate::value::js_nanbox_pointer(p as i64))
}

/// `has_arg` is an explicit compile-time flag (codegen passes 0/1 based on
/// whether `new String(...)` was given an argument), NOT an inference from
/// `value.is_undefined()` — a *present* argument that evaluates to
/// `undefined` at runtime (`new String(x)` where `x` holds `undefined`) must
/// still box to `"undefined"`, distinct from the no-arg `""` default. Both
/// would otherwise collapse to the same NaN-boxed `undefined` bits and be
/// indistinguishable here.
#[unsafe(no_mangle)]
pub extern "C" fn js_boxed_string_new(value: f64, has_arg: i32) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let value = scope.root_nanbox_f64(value);
        let payload = if has_arg == 0 {
            crate::value::js_nanbox_string(
                crate::string::js_string_from_bytes(std::ptr::null(), 0) as i64
            )
        } else {
            crate::object::global_this::host_string_intrinsics::to_string(value.get_nanbox_f64())
        };
        let payload = scope.root_nanbox_f64(payload);
        let prototype = scope.root_nanbox_f64(
            crate::object::global_this::host_string_intrinsics::primitive_prototype(
                payload.get_nanbox_f64(),
            )
            .expect("native String ToObject has a String payload"),
        );
        return native_string_object(payload.get_nanbox_f64(), prototype.get_nanbox_f64());
    }
    let obj = crate::object::js_object_alloc(CLASS_ID_BOXED_STRING, 0);
    // #6949(b): both branches below allocate — `js_string_from_bytes` for the
    // empty-string case and `js_string_coerce` otherwise, the latter running a
    // user `toString`/`valueOf` for a POINTER_TAG value — so either can collect
    // and EVACUATE while `obj` sits in a raw Rust local. Every use below
    // (`register_boxed_primitive_payload`, the `install_string_wrapper_length`
    // call, `attach_boxed_primitive_prototype`, and the returned NaN-box)
    // dereferences or keys on it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_handle = scope.root_raw_mut_ptr(obj);
    let (ptr, obj) = obj_handle.across_mut::<crate::object::ObjectHeader, _>(|| {
        // `new String()` (no args) is spec'd to box "", not "undefined".
        if has_arg == 0 {
            crate::string::js_string_from_bytes(std::ptr::null(), 0)
        } else {
            // ECMA-262 §22.1.1 step 2b: ToString(value) — throws TypeError for Symbol.
            if unsafe { crate::symbol::js_is_symbol(value) } != 0 {
                crate::collection_iter::throw_type_error(
                    "Cannot convert a Symbol value to a string",
                );
            }
            js_string_coerce(value)
        }
    });
    let boxed = f64::from_bits(crate::value::JSValue::string_ptr(ptr).bits());
    register_boxed_primitive_payload(obj, boxed);
    // #9810: character indices are virtual String exotic properties. Index
    // keys and values are produced on demand; boxing never walks the string.
    install_string_wrapper_length(obj, ptr);
    obj_handle.with_mut_ptr(|obj| attach_boxed_primitive_prototype(obj, CLASS_ID_BOXED_STRING));
    // Those virtual indices are own keys the shape does not list, so a
    // shape-keyed read must not answer an index from the prototype chain.
    let obj = obj_handle.with_mut_ptr(|obj: *mut crate::object::ObjectHeader| obj as usize);
    unsafe { crate::object::proto_validity::mark_exotic_read_receiver(obj) };
    obj_handle.with_mut_ptr(|obj: *mut crate::object::ObjectHeader| {
        crate::value::js_nanbox_pointer(obj as i64)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_boxed_boolean_new(value: f64) -> f64 {
    let obj = crate::object::js_object_alloc(CLASS_ID_BOXED_BOOLEAN, 0);
    let boxed =
        f64::from_bits(crate::value::JSValue::bool(crate::value::js_is_truthy(value) != 0).bits());
    register_boxed_primitive_payload(obj, boxed);
    attach_boxed_primitive_prototype(obj, CLASS_ID_BOXED_BOOLEAN);
    crate::value::js_nanbox_pointer(obj as i64)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_boxed_bigint_new(value: f64) -> f64 {
    let obj = crate::object::js_object_alloc(CLASS_ID_BOXED_BIGINT, 0);
    register_boxed_primitive_payload(obj, value);
    attach_boxed_primitive_prototype(obj, CLASS_ID_BOXED_BIGINT);
    crate::value::js_nanbox_pointer(obj as i64)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_boxed_symbol_new(value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let obj = scope.root_raw_mut_ptr(crate::object::js_object_alloc(CLASS_ID_BOXED_SYMBOL, 0));
    obj.with_mut_ptr::<crate::object::ObjectHeader, _>(|obj| {
        register_boxed_primitive_payload(obj, value.get_nanbox_f64())
    });
    obj.with_mut_ptr::<crate::object::ObjectHeader, _>(|obj| {
        attach_boxed_primitive_prototype(obj, CLASS_ID_BOXED_SYMBOL)
    });
    obj.with_mut_ptr::<crate::object::ObjectHeader, _>(|obj| {
        crate::value::js_nanbox_pointer(obj as i64)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxed_primitive_probe_rejects_pointer_tagged_native_handles() {
        let fetch_family_handle = crate::value::js_nanbox_pointer(0x40001);
        assert!(boxed_primitive_payload(fetch_family_handle).is_none());
    }

    /// #9713: a positive subnormal number is a bare word that spells an
    /// address (`1e-310` is `0x1268_8b70_e62b`). `Number.prototype.toString`
    /// asks this probe whether its receiver is a wrapper, so the probe must
    /// decide by allocator ownership, never by magnitude, or it reads a header
    /// out of unmapped memory. A wrapper handed over as a bare word is still
    /// recognised.
    #[test]
    fn boxed_primitive_probe_reads_a_bare_word_only_when_the_allocator_owns_it() {
        let subnormal = 1e-310f64;
        assert_eq!(subnormal.to_bits() >> 48, 0, "premise: a bare word");
        assert!(
            crate::value::addr_class::is_plausible_heap_addr(subnormal.to_bits() as usize),
            "premise: magnitude alone admits it"
        );
        assert!(boxed_primitive_payload(subnormal).is_none());

        let wrapper = js_boxed_number_new(42.0);
        let bare = f64::from_bits(crate::value::js_nanbox_get_pointer(wrapper) as u64);
        assert_eq!(
            bare.to_bits() >> 48,
            0,
            "premise: the wrapper as a bare word"
        );
        let (class_id, payload) =
            boxed_primitive_payload(bare).expect("an owned bare wrapper is still a wrapper");
        assert_eq!(class_id, CLASS_ID_BOXED_NUMBER);
        assert_eq!(payload, 42.0);
    }

    /// A `String` wrapper's character indices are own keys its shape does not
    /// list, so its reads must never be answered from its shape and chain.
    #[test]
    fn a_string_wrapper_is_an_exotic_read_receiver() {
        let text = crate::string::js_string_from_bytes(b"abc".as_ptr(), 3);
        let wrapper = js_boxed_string_new(crate::value::js_nanbox_string(text as i64), 1);
        let addr = crate::value::js_nanbox_get_pointer(wrapper) as usize;
        assert!(unsafe { crate::object::proto_validity::object_is_exotic_read_receiver(addr) });
    }
}
