use super::*;
use std::collections::HashMap;

/// A registered class identity; method registration also publishes it here.
pub fn is_class_id_registered(class_id: u32) -> bool {
    class_id != 0
        && (REGISTERED_CLASS_IDS
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|set| set.contains(&class_id)))
            .unwrap_or(false)
            || super::declarations::class_declaration(class_id)
                .is_some_and(|decl| decl.is_record()))
}

/// An unbuilt holder is a CLASS identity fact. Registration precedes
/// instances, and publishing its surface makes negative probes decline.
pub(super) fn publish_unbuilt_holder(class_id: u32, has_surface: bool) {
    let pid = crate::object::shapes::PROTO_ID_CLASS | u64::from(class_id);
    if crate::object::shapes::identity_prototype_word(pid) == 0 && has_surface {
        crate::object::shapes::write_identity_word(pid, crate::value::TAG_UNDEFINED);
    }
    let mut registered = REGISTERED_CLASS_IDS.write().unwrap();
    registered
        .get_or_insert_with(Default::default)
        .insert(class_id);
}

/// The string member order class `class_id`'s static record declares for
/// `name` (instance methods only; static members keep their registrations).
pub(crate) fn record_string_member_order(
    class_id: u32,
    is_static: bool,
    name: &[u8],
) -> Option<u32> {
    if is_static {
        return None;
    }
    super::declarations::class_declaration(class_id)?.record_method_order(name)
}

/// A class's string member order: the run-time entry (a change: a computed
/// key, a retirement), else its static record's.
pub(crate) fn class_string_member_order(
    orders: Option<&crate::object::class_image::StringMemberOrderTable>,
    class_id: u32,
    is_static: bool,
    name: &[u8],
) -> Option<u32> {
    orders
        .and_then(|map| {
            crate::object::class_image::string_member_order(map, class_id, is_static, name)
        })
        .or_else(|| record_string_member_order(class_id, is_static, name))
}

pub(crate) fn record_class_string_member_order(
    class_id: u32,
    name: Vec<u8>,
    is_static: bool,
    definition_order: u32,
) {
    if class_id == 0 {
        return;
    }
    // The record's order is the entry module init used to write: the first
    // run-time entry for the key merges with it (R-CLASS-RECORD-STATIC).
    let declared = record_string_member_order(class_id, is_static, &name);
    let mut guard = match CLASS_STRING_MEMBER_ORDERS.write() {
        Ok(guard) => guard,
        Err(_) => return,
    };
    if guard.is_none() {
        *guard = Some(HashMap::new());
    }
    guard
        .as_mut()
        .unwrap()
        .entry((class_id, is_static, name))
        // A later getter/setter or duplicate method redefines the existing
        // property without moving it in [[OwnPropertyKeys]].
        .and_modify(|order| *order = (*order).min(definition_order))
        .or_insert(declared.map_or(definition_order, |d| d.min(definition_order)));
    drop(guard);
}

/// A configurable class element that is deleted and later recreated is a new
/// property and must move to the end of its string-key partition. Keep the
/// dispatch registry entry for fast calls, but retire its declaration-order
/// position until a future class evaluation explicitly registers it again.
pub(crate) fn invalidate_class_string_member_order(class_id: u32, name: &str, is_static: bool) {
    invalidate_class_string_member_order_bytes(class_id, name.as_bytes(), is_static);
}

pub(crate) fn invalidate_class_string_member_order_bytes(
    class_id: u32,
    name: &[u8],
    is_static: bool,
) {
    if class_id == 0 {
        return;
    }
    let mut guard = match CLASS_STRING_MEMBER_ORDERS.write() {
        Ok(guard) => guard,
        Err(_) => return,
    };
    if guard.is_none() {
        *guard = Some(HashMap::new());
    }
    guard
        .as_mut()
        .unwrap()
        .insert((class_id, is_static, name.to_vec()), u32::MAX);
    drop(guard);
}

/// Record the ClassBody position of a non-computed string-keyed method or
/// accessor. Codegen emits this beside the existing dispatch registration;
/// computed keys record the same metadata after runtime ToPropertyKey.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_register_class_string_member_order(
    class_id: i64,
    name_ptr: *const u8,
    name_len: i64,
    is_static: i64,
    definition_order: i64,
) {
    if class_id <= 0 || name_ptr.is_null() || name_len < 0 {
        return;
    }
    let name = std::slice::from_raw_parts(name_ptr, name_len as usize).to_vec();
    record_class_string_member_order(
        class_id as u32,
        name,
        is_static != 0,
        definition_order as u32,
    );
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_REGISTER_CLASS_STRING_MEMBER_ORDER: unsafe extern "C" fn(
    i64,
    *const u8,
    i64,
    i64,
    i64,
) = js_register_class_string_member_order;

/// Unit tests declare a class's methods one at a time (codegen emits one
/// constant declaration per class, `declarations.rs`).
#[cfg(test)]
pub(crate) unsafe extern "C" fn js_register_class_method(
    class_id: i64,
    name_ptr: *const u8,
    name_len: i64,
    func_ptr: i64,
    param_count: i64,
    has_synthetic_arguments: i64,
    has_rest: i64,
) {
    js_register_class_method_with_entry(
        class_id,
        name_ptr,
        name_len,
        func_ptr,
        param_count,
        has_synthetic_arguments,
        has_rest,
        0,
    );
}

/// [`js_register_class_method`] with the method's closure-convention entry.
#[cfg(test)]
pub(crate) unsafe extern "C" fn js_register_class_method_with_entry(
    class_id: i64,
    name_ptr: *const u8,
    name_len: i64,
    func_ptr: i64,
    param_count: i64,
    has_synthetic_arguments: i64,
    has_rest: i64,
    entry: i64,
) {
    if name_ptr.is_null() || name_len < 0 {
        return;
    }
    let name = std::slice::from_raw_parts(name_ptr, name_len as usize);
    super::declarations::test_declare_member(
        class_id as u32,
        name,
        super::declarations::test_method_member(
            func_ptr as usize,
            param_count as u32,
            has_synthetic_arguments != 0,
            has_rest != 0,
            entry as usize,
        ),
    );
}

/// Unit tests set a declared method's closure-convention entry after
/// declaring it.
#[cfg(test)]
pub(crate) unsafe extern "C" fn js_register_class_method_entry(
    class_id: i64,
    name_ptr: *const u8,
    name_len: i64,
    entry: i64,
) {
    if class_id == 0 || name_ptr.is_null() || name_len <= 0 || entry == 0 {
        return;
    }
    let Ok(name) = std::str::from_utf8(std::slice::from_raw_parts(name_ptr, name_len as usize))
    else {
        return;
    };
    super::declarations::test_set_method_entry(class_id as u32, name, entry as usize);
}

/// Unit tests set a class's compiler birth-shape candidate.
#[cfg(test)]
pub extern "C" fn js_register_class_prototype_shape(class_id: u32, shape_id: u32) {
    super::declarations::test_declare_birth_shape(class_id, shape_id);
}

pub(crate) fn class_own_accessor_ptrs_bytes(class_id: u32, name: &[u8]) -> Option<(usize, usize)> {
    let decl = super::declarations::class_accessor_decl_bytes(class_id, name)?;
    (decl.get != 0 || decl.set != 0).then_some((decl.get, decl.set))
}

/// [`class_own_accessor_ptrs_bytes`] for the accessor whose halves sit at `at`.
pub(crate) fn class_own_accessor_ptrs_at(
    class_id: u32,
    at: super::declarations::DeclAt,
) -> Option<(usize, usize)> {
    let decl = super::declarations::class_accessor_decl_at(class_id, at)?;
    (decl.get != 0 || decl.set != 0).then_some((decl.get, decl.set))
}

/// The spec `.length` of the setter half at `at`.
pub(crate) fn class_own_setter_length_at(
    class_id: u32,
    at: super::declarations::DeclAt,
) -> Option<u32> {
    super::declarations::class_accessor_decl_at(class_id, at)?.set_length
}

/// The compiled entries of the ClassBody static accessor `name` of `class_id`
/// as REGISTERED (`CLASS_STATIC_ACCESSORS`): the input the class function
/// object's accessor property is built from, not the property itself — a
/// deleted or redefined accessor is still registered. Private (`#x`) static
/// accessors live only here.
pub(crate) fn class_registered_static_accessor_ptrs(
    class_id: u32,
    name: &str,
) -> Option<(usize, usize)> {
    class_registered_static_accessor_ptrs_bytes(class_id, name.as_bytes())
}

pub(crate) fn class_registered_static_accessor_ptrs_bytes(
    class_id: u32,
    name: &[u8],
) -> Option<(usize, usize)> {
    let guard = CLASS_STATIC_ACCESSORS.read().ok()?;
    let reg = guard.as_ref()?;
    let decl = reg.get(&class_id)?.get(name).copied()?;
    (decl.get != 0 || decl.set != 0).then_some((decl.get, decl.set))
}

pub(crate) fn class_own_setter_length_bytes(
    class_id: u32,
    name: &[u8],
    is_static: bool,
) -> Option<u32> {
    if is_static {
        let guard = CLASS_STATIC_ACCESSORS.read().ok()?;
        guard.as_ref()?.get(&class_id)?.get(name)?.set_length
    } else {
        super::declarations::class_accessor_decl_bytes(class_id, name)?.set_length
    }
}

/// The accessor trampolines' infos: every reflected accessor value shares one
/// per body, so [`class_accessor_source_func_ptr`]'s code compare holds.
static CLASS_ACCESSOR_GETTER_THUNK_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        class_accessor_getter_thunk as crate::codegen_abi::JsBody0<crate::closure::ClosureHeader>,
    );
static CLASS_ACCESSOR_SETTER_THUNK_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        class_accessor_setter_thunk as crate::codegen_abi::JsBody1<crate::closure::ClosureHeader>,
    );

static CLASS_STATIC_ACCESSOR_GETTER_THUNK_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        class_static_accessor_getter_thunk
            as crate::codegen_abi::JsBody0<crate::closure::ClosureHeader>,
    );
static CLASS_STATIC_ACCESSOR_SETTER_THUNK_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        class_static_accessor_setter_thunk
            as crate::codegen_abi::JsBody1<crate::closure::ClosureHeader>,
    );

/// Trampoline giving a raw vtable getter func_ptr (`fn(this) -> f64`) the
/// closure calling convention. The receiver is the `this` argument passed
/// by the method-call dispatch the closure value travels through.
extern "C" fn class_accessor_getter_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let raw = crate::closure::js_closure_get_capture_ptr(closure, 0) as usize;
    if raw == 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let this = this.as_f64();
    let f = unsafe { crate::closure::body_call::js_method_body_fn!(raw as *const u8;) };
    f(this)
}

static CLASS_ACCESSOR_HOME_GETTER_THUNK_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        class_accessor_home_getter_thunk
            as crate::codegen_abi::JsBody0<crate::closure::ClosureHeader>,
    );
static CLASS_ACCESSOR_HOME_SETTER_THUNK_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        class_accessor_home_setter_thunk
            as crate::codegen_abi::JsBody1<crate::closure::ClosureHeader>,
    );

/// [`class_accessor_getter_thunk`] for a getter at home in one evaluation of
/// its class, the second capture.
extern "C" fn class_accessor_home_getter_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let raw = crate::closure::js_closure_get_capture_ptr(closure, 0) as usize;
    let home = crate::closure::js_closure_get_capture_f64(closure, 1);
    let f = unsafe { crate::closure::body_call::js_method_body_fn!(raw as *const u8;) };
    super::borrowed_method::call_at_home(home, raw, this.as_f64(), f)
}

extern "C" fn class_accessor_home_setter_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let raw = crate::closure::js_closure_get_capture_ptr(closure, 0) as usize;
    let home = crate::closure::js_closure_get_capture_f64(closure, 1);
    let f = unsafe { crate::closure::body_call::js_method_body_fn!(raw as *const u8; a0) };
    super::borrowed_method::call_at_home(home, raw, this.as_f64(), |this| f(this, value))
}

/// Run the raw static accessor body behind `closure` on `this`, in its home:
/// the second capture, the class (or class evaluation) that defined it.
/// Reflection hands the function out, so `this` can be any value.
#[inline]
fn call_static_accessor_at_home(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    body: impl FnOnce(*const u8) -> f64,
) -> f64 {
    let raw = crate::closure::js_closure_get_capture_ptr(closure, 0) as usize;
    if raw == 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let home = crate::closure::js_closure_get_capture_f64(closure, 1);
    crate::object::static_this_arm_if_unarmed(this.as_f64());
    crate::object::class_value::run_static_accessor_at(home, this.as_f64(), || {
        body(raw as *const u8)
    })
}

/// Trampoline for a raw STATIC getter func_ptr (`fn() -> f64`).
extern "C" fn class_static_accessor_getter_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    call_static_accessor_at_home(closure, this, |raw| {
        let f = unsafe { crate::closure::body_call::js_bare_body_fn!(raw;) };
        f()
    })
}

/// Trampoline for a raw STATIC setter func_ptr (`fn(value) -> f64`): the
/// value is its only parameter.
extern "C" fn class_static_accessor_setter_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    call_static_accessor_at_home(closure, this, |raw| {
        let f = unsafe { crate::closure::body_call::js_bare_body_fn!(raw; value) };
        f(value)
    })
}

/// Trampoline for a raw vtable setter func_ptr (`fn(this, value) -> f64`).
extern "C" fn class_accessor_setter_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let raw = crate::closure::js_closure_get_capture_ptr(closure, 0) as usize;
    if raw == 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let this = this.as_f64();
    let f = unsafe { crate::closure::body_call::js_method_body_fn!(raw as *const u8; a0) };
    f(this, value)
}

/// Return the raw getter/setter body wrapped by a descriptor-reflection
/// accessor closure. The wrapper has its own calling-convention thunk, while
/// Function.prototype.toString must consult the original MethodDefinition.
pub(crate) unsafe fn class_accessor_source_func_ptr(
    closure: *const crate::closure::ClosureHeader,
) -> Option<usize> {
    if closure.is_null() || crate::closure::real_capture_count((*closure).capture_count) < 1 {
        return None;
    }
    let thunk = (*closure).code();
    if thunk != class_accessor_getter_thunk as *const u8
        && thunk != class_accessor_setter_thunk as *const u8
        && thunk != class_accessor_home_getter_thunk as *const u8
        && thunk != class_accessor_home_setter_thunk as *const u8
        && thunk != class_static_accessor_getter_thunk as *const u8
        && thunk != class_static_accessor_setter_thunk as *const u8
    {
        return None;
    }
    let raw = crate::closure::js_closure_get_capture_ptr(closure, 0) as usize;
    (raw != 0).then_some(raw)
}

/// Wrap a raw class accessor func_ptr as a callable function VALUE for
/// descriptor reflection (`Object.getOwnPropertyDescriptor(C.prototype,
/// "x").get`). Built-in-shaped: `.length` 0/1, no `.prototype`, native
/// `toString` form. `prop_name` is the accessor's property key — the spec
/// `.name` of a `get`/`set` accessor is the key prefixed with `"get "`/`"set "`
/// (Function Definitions: SetFunctionName with the "get"/"set" prefix), e.g.
/// `Object.getOwnPropertyDescriptor(C.prototype, "x").get.name === "get x"`.
///
/// `setter_length` is the setter's spec `.length` as the class accessor table
/// recorded it ([`AccessorDecl::set_length`]); ignored for a getter.
pub(crate) fn class_accessor_function_value(
    raw_ptr: usize,
    is_setter: bool,
    is_static: bool,
    prop_name: &str,
    setter_length: Option<u32>,
    home: Option<f64>,
) -> f64 {
    class_accessor_function_value_bytes(
        raw_ptr,
        is_setter,
        is_static,
        prop_name.as_bytes(),
        setter_length,
        home,
    )
}

pub(crate) fn class_accessor_function_value_bytes(
    raw_ptr: usize,
    is_setter: bool,
    is_static: bool,
    prop_name: &[u8],
    setter_length: Option<u32>,
    home: Option<f64>,
) -> f64 {
    if raw_ptr == 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    // The thunk matches the entry calling convention: an instance entry takes
    // the receiver as a parameter, a static one is a bare body.
    let thunk = match (is_setter, is_static, home.is_some()) {
        (true, false, false) => &CLASS_ACCESSOR_SETTER_THUNK_INFO,
        (false, false, false) => &CLASS_ACCESSOR_GETTER_THUNK_INFO,
        (true, false, true) => &CLASS_ACCESSOR_HOME_SETTER_THUNK_INFO,
        (false, false, true) => &CLASS_ACCESSOR_HOME_GETTER_THUNK_INFO,
        (true, true, _) => &CLASS_STATIC_ACCESSOR_SETTER_THUNK_INFO,
        (false, true, _) => &CLASS_STATIC_ACCESSOR_GETTER_THUNK_INFO,
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let home = home.map(|home| scope.root_nanbox_f64(home));
    let closure = crate::closure::js_closure_alloc(thunk, 1 + u32::from(home.is_some()));
    if closure.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let closure = scope.root_raw_mut_ptr(closure);
    closure.with_mut_ptr(|closure| {
        crate::closure::closure_set_code_word(closure, 0, raw_ptr);
        if let Some(home) = &home {
            crate::closure::js_closure_set_capture_f64(closure, 1, home.get_nanbox_f64());
        }
    });
    // Spec `.length`: params before the first default/rest. A getter takes no
    // params (0); a setter takes exactly one formal param — but `set m(x = 42)`
    // has `.length === 0` (defaults don't count). Codegen records the setter's
    // default-aware spec length with the setter in the class accessor table
    // (`js_register_class_setter`'s `spec_length`). Fall back to the fixed 1
    // when none was recorded (e.g. a `defineProperty`-installed half).
    let spec_length = if is_setter {
        setter_length.unwrap_or(1)
    } else {
        0
    };
    // Spec `.name` = "get <key>" / "set <key>" with attributes
    // { writable: false, enumerable: false, configurable: true } (mirrors the
    // `Function.prototype.bind` name path). Without this the reflected accessor
    // value's `.name` defaulted to "" — refs class/.../fn-name-accessor-{get,set}.
    let prefix = if is_setter {
        b"set ".as_slice()
    } else {
        b"get ".as_slice()
    };
    let mut fn_name = Vec::with_capacity(prefix.len() + prop_name.len());
    fn_name.extend_from_slice(prefix);
    fn_name.extend_from_slice(prop_name);
    let name_ptr = crate::string::js_string_from_bytes(fn_name.as_ptr(), fn_name.len() as u32);
    let name = scope.root_string_ptr(name_ptr);
    closure.with_mut_ptr::<crate::closure::ClosureHeader, _>(|closure| {
        let name_value = name.with_const_ptr::<crate::StringHeader, _>(|name| {
            f64::from_bits(
                crate::value::JSValue::string_ptr(name as *mut crate::StringHeader).bits(),
            )
        });
        let attrs = crate::object::PropertyAttrs::new(false, false, true);
        let entry = crate::object::key_attrs::attr_bits_to_entry(attrs.bits);
        let closure = closure as usize;
        super::super::native_module::set_builtin_closure_non_constructable(closure);
        if !crate::closure::closure_define_first_props_with_attrs(
            closure,
            &[("length", spec_length as f64), ("name", name_value)],
            &[entry, entry],
        ) {
            super::super::native_module::set_builtin_closure_length(closure, spec_length);
            crate::closure::closure_define_data_with_attrs(closure, "name", name_value, attrs);
        }
        crate::value::js_nanbox_pointer(closure as i64)
    })
}

/// Unit tests declare a class's accessor halves one at a time (codegen emits
/// one constant declaration per class, `declarations.rs`).
#[cfg(test)]
pub(crate) unsafe extern "C" fn js_register_class_getter(
    class_id: i64,
    name_ptr: *const u8,
    name_len: i64,
    func_ptr: i64,
) {
    if name_ptr.is_null() || name_len < 0 || func_ptr == 0 {
        return;
    }
    super::declarations::test_declare_member(
        class_id as u32,
        std::slice::from_raw_parts(name_ptr, name_len as usize),
        super::declarations::test_accessor_member(func_ptr as usize, false, None),
    );
}

/// The setter half of [`js_register_class_getter`]; `spec_length` is the
/// setter's spec `.length`.
#[cfg(test)]
pub(crate) unsafe extern "C" fn js_register_class_setter(
    class_id: i64,
    name_ptr: *const u8,
    name_len: i64,
    func_ptr: i64,
    spec_length: i32,
) {
    if name_ptr.is_null() || name_len < 0 || func_ptr == 0 {
        return;
    }
    super::declarations::test_declare_member(
        class_id as u32,
        std::slice::from_raw_parts(name_ptr, name_len as usize),
        super::declarations::test_accessor_member(
            func_ptr as usize,
            true,
            u32::try_from(spec_length).ok(),
        ),
    );
}

/// Register a `static get name()` accessor on the class *constructor*
/// (`CLASS_STATIC_ACCESSORS`), not the instance vtable — a static accessor is
/// an own property of `C`, reachable via `C.name` / `C[name]`, and must NOT
/// appear on `C.prototype` or instances. The read/write dispatch already
/// consults `CLASS_STATIC_ACCESSORS` (`class_static_accessor_getter_value` /
/// `class_static_accessor_setter_apply`); this populates it.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_register_class_static_getter(
    class_id: i64,
    name_ptr: *const u8,
    name_len: i64,
    func_ptr: i64,
) {
    register_class_static_accessor_half(class_id, name_ptr, name_len, func_ptr, true, None);
}

/// Register a `static set name(v)` accessor. See `js_register_class_static_getter`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_register_class_static_setter(
    class_id: i64,
    name_ptr: *const u8,
    name_len: i64,
    func_ptr: i64,
    spec_length: i32,
) {
    register_class_static_accessor_half(
        class_id,
        name_ptr,
        name_len,
        func_ptr,
        false,
        u32::try_from(spec_length).ok(),
    );
}

// These two are only ever called from codegen-emitted module-init IR (no Rust
// caller), so the auto-optimize whole-program-LLVM build would dead-strip them
// without an anchor. Pin each via a `#[used]` static (mirrors node_v8.rs).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_REGISTER_STATIC_GETTER: unsafe extern "C" fn(i64, *const u8, i64, i64) =
    js_register_class_static_getter;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_REGISTER_STATIC_SETTER: unsafe extern "C" fn(i64, *const u8, i64, i64, i32) =
    js_register_class_static_setter;

/// Record the spec `.length` (params before the first default/rest) for a class
/// method or accessor. Codegen emits one call per method at module init.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_register_class_method_bind_length(
    class_id: i64,
    name_ptr: *const u8,
    name_len: i64,
    length: i64,
) {
    if name_ptr.is_null() || name_len < 0 {
        return;
    }
    let name = std::slice::from_raw_parts(name_ptr, name_len as usize).to_vec();
    let mut guard = match CLASS_METHOD_BIND_LENGTHS.write() {
        Ok(g) => g,
        Err(_) => return,
    };
    if guard.is_none() {
        *guard = Some(HashMap::new());
    }
    guard
        .as_mut()
        .unwrap()
        .insert((class_id as u32, name), length as u32);
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_REGISTER_METHOD_BIND_LENGTH: unsafe extern "C" fn(i64, *const u8, i64, i64) =
    js_register_class_method_bind_length;

/// Record the spec `.length` for a STATIC method (params before the first
/// default/rest). Codegen emits one call per static method at module init.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_register_class_static_method_bind_length(
    class_id: i64,
    name_ptr: *const u8,
    name_len: i64,
    length: i64,
) {
    if name_ptr.is_null() || name_len < 0 {
        return;
    }
    let name = std::slice::from_raw_parts(name_ptr, name_len as usize).to_vec();
    let mut guard = match CLASS_STATIC_METHOD_BIND_LENGTHS.write() {
        Ok(g) => g,
        Err(_) => return,
    };
    if guard.is_none() {
        *guard = Some(HashMap::new());
    }
    guard
        .as_mut()
        .unwrap()
        .insert((class_id as u32, name), length as u32);
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_REGISTER_STATIC_METHOD_BIND_LENGTH: unsafe extern "C" fn(i64, *const u8, i64, i64) =
    js_register_class_static_method_bind_length;

unsafe fn register_class_static_accessor_half(
    class_id: i64,
    name_ptr: *const u8,
    name_len: i64,
    func_ptr: i64,
    is_getter: bool,
    set_length: Option<u32>,
) {
    // Empty-string keys (`static get ''()`) are legal — admit `name_len == 0`
    // as long as the pointer is non-null.
    let name = if name_ptr.is_null() || name_len < 0 {
        return;
    } else {
        std::slice::from_raw_parts(name_ptr, name_len as usize).to_vec()
    };
    {
        let mut guard = CLASS_STATIC_ACCESSORS.write().unwrap();
        if guard.is_none() {
            *guard = Some(crate::fast_hash::new_ptr_hash_map());
        }
        let entry = guard
            .as_mut()
            .unwrap()
            .entry(class_id as u32)
            .or_default()
            .entry(name.clone())
            .or_default();
        if is_getter {
            entry.get = func_ptr as usize;
        } else {
            entry.set = func_ptr as usize;
            entry.set_length = set_length;
        }
    }
    crate::object::class_value::note_intrinsic_registration_bytes(class_id as u32, &name);
}
