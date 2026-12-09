//! Realm-owned RegExp graph. Algorithms and matcher storage remain current Perex.
use super::host_core_intrinsics::{
    completion, define_data, factory_function, intrinsic_default_prototype, protected,
};
use crate::regex::{native_intrinsics as native, perex_api as api, perex_dispatch as dispatch};
use crate::{
    closure::{ClosureHeader, JsFunctionInfo, JsThis},
    gc::RuntimeHandleScope,
    object::{
        global_this_tables::{self, BuiltinConstructorIdentity as Identity},
        host_objects::HostObjectResult,
    },
    value::{JSValue, TAG_UNDEFINED},
};
const FLAGS: u32 =
    crate::closure::FN_BUILTIN | crate::closure::FN_STRICT | crate::closure::FN_NON_CONSTRUCTOR;
fn boxed<T>(p: *const T) -> f64 {
    crate::value::js_nanbox_pointer(p as i64)
}
fn text(s: &str) -> f64 {
    crate::value::js_nanbox_string(
        crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32) as i64,
    )
}
fn fail(message: &[u8]) -> ! {
    crate::object::throw_object_type_error(message)
}
pub(crate) fn owner_prototype(owner: f64, family: u32) -> f64 {
    intrinsic_default_prototype(owner, family)
        .unwrap_or_else(|| fail(b"RegExp intrinsic requires its actual creation realm"))
}
extern "C" fn regexp_call(
    closure: *const ClosureHeader,
    _this: JsThis,
    pattern: f64,
    flags: f64,
) -> f64 {
    if !crate::gc::host_active() {
        return boxed(crate::regex::js_regexp_construct_call(pattern, flags));
    }
    native::call(boxed(closure), pattern, flags)
}
pub(crate) const fn call_info() -> *const JsFunctionInfo {
    crate::fn_info!(regexp_call,2; with_declared(2),with_length(2),with_flags(crate::closure::FN_BUILTIN|crate::closure::FN_STRICT))
}
pub(crate) fn constructor_info() -> &'static JsFunctionInfo {
    unsafe { &*call_info() }
}
pub(crate) fn owned(receiver: f64) -> bool {
    if !crate::gc::host_active() {
        return false;
    }
    if crate::regex::regexp_data_of(receiver).is_some() {
        return true;
    }
    if receiver.to_bits() & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return false;
    }
    let raw = (receiver.to_bits() & crate::value::POINTER_MASK) as usize;
    let Some(header) = crate::gc::host_header(raw) else {
        return false;
    };
    let header = unsafe { header.as_ref() };
    header.obj_type == crate::gc::GC_TYPE_OBJECT
        && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
        && header.size as usize
            >= crate::gc::GC_HEADER_SIZE + std::mem::size_of::<crate::object::ObjectHeader>()
        && unsafe { (*(raw as *const crate::object::ObjectHeader)).class_id }
            == crate::regex::REGEXP_STRING_ITERATOR_CLASS_ID
}
/// The shared native method tower must use ordinary Get plus actual native
/// invocation before legacy name-dispatch; overrides and explicit next matter.
pub(crate) unsafe fn try_call_key(
    receiver: f64,
    key: f64,
    args: *const f64,
    count: usize,
) -> Option<f64> {
    if !owned(receiver) {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let key = scope.root_nanbox_f64(key);
    assert!(count == 0 || !args.is_null());
    let args = if count == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(args, count)
    };
    let args = scope.root_nanbox_f64_slice(args);
    let method = scope.root_nanbox_f64(crate::proxy::js_reflect_get_with_explicit_receiver(
        receiver.get_nanbox_f64(),
        key.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
    ));
    if !crate::collection_iter::is_callable(method.get_nanbox_f64()) {
        crate::closure::throw_not_callable();
    }
    let args = RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
    let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
    Some(
        match crate::object::host_global::invoke_function(
            method.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
            &args,
        ) {
            Ok(value) => value,
            Err(reason) => crate::exception::throw_open(reason),
        },
    )
}
pub(crate) fn is_constructor_identity(identity: Identity) -> bool {
    identity == Identity::RegExp
}
pub(crate) unsafe fn construct_direct(function: f64, args: &[f64], new_target: f64) -> Option<f64> {
    if global_this_tables::constructor_identity(function) != Some(Identity::RegExp) {
        return None;
    }
    Some(native::construct(function, args, Some(new_target)))
}

// Only this getter's actual realm prototype is the special unbranded sentinel.
// A foreign intrinsic prototype is NOT a RegExp and must fail the brand test.
fn flag(closure: *const ClosureHeader, this: JsThis, letter: char) -> f64 {
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(boxed(closure));
    let receiver = scope.root_nanbox_f64(this.as_f64());
    if let Some(data) = crate::regex::regexp_data_of(receiver.get_nanbox_f64()) {
        return f64::from_bits(JSValue::bool(unsafe { (*data).has_flag(letter) }).bits());
    }
    let prototype = scope.root_nanbox_f64(owner_prototype(function.get_nanbox_f64(), 28));
    if receiver.get_nanbox_u64() == prototype.get_nanbox_u64() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    fail(b"RegExp flag getter called on incompatible receiver")
}
macro_rules! flag_getters { ($( $name:ident => $letter:literal ),* $(,)?) => {$(
    extern "C" fn $name(c:*const ClosureHeader,t:JsThis)->f64 { flag(c,t,$letter) }
)*}; }
flag_getters! { dot_all=>'s', global=>'g', has_indices=>'d', ignore_case=>'i',
multiline=>'m', sticky=>'y', unicode=>'u', unicode_sets=>'v' }
extern "C" fn source(c: *const ClosureHeader, t: JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(boxed(c));
    let receiver = scope.root_nanbox_f64(t.as_f64());
    if crate::regex::regexp_data_of(receiver.get_nanbox_f64()).is_some() {
        return crate::value::js_nanbox_string(crate::regex::js_regexp_get_source(
            crate::value::js_nanbox_get_pointer(receiver.get_nanbox_f64())
                as *const crate::regex::RegExpHeader,
        ) as i64);
    }
    let prototype = scope.root_nanbox_f64(owner_prototype(function.get_nanbox_f64(), 28));
    if receiver.get_nanbox_u64() == prototype.get_nanbox_u64() {
        return text("(?:)");
    }
    fail(b"RegExp source getter called on incompatible receiver")
}
extern "C" fn flags(_c: *const ClosureHeader, t: JsThis) -> f64 {
    crate::value::js_nanbox_string(
        api::finish(crate::regex::perex_match_search::flags(t.as_f64())) as i64,
    )
}
extern "C" fn exec(c: *const ClosureHeader, t: JsThis, arg: f64) -> f64 {
    native::exec(boxed(c), t.as_f64(), arg)
}
extern "C" fn test(c: *const ClosureHeader, t: JsThis, arg: f64) -> f64 {
    api::finish((|| {
        dispatch::require_object(t.as_f64())?;
        let scope = RuntimeHandleScope::new();
        let function = scope.root_nanbox_f64(boxed(c));
        let receiver = scope.root_nanbox_f64(t.as_f64());
        let arg = scope.root_nanbox_f64(arg);
        let input = scope.root_string_ptr(dispatch::to_string(&arg)?);
        let found = dispatch::execute_owned(
            &receiver,
            &input,
            false,
            &mut perex::Budget::new(api::WORK),
            &crate::regex::perex_memory::MemoryBudget::new(api::SCRATCH_BYTES),
            &mut crate::regex::perex_runtime::poll,
            None,
            Some(&function),
        )?;
        Ok(f64::from_bits(JSValue::bool(found.is_some()).bits()))
    })())
}
extern "C" fn compile(_c: *const ClosureHeader, t: JsThis, p: f64, f: f64) -> f64 {
    native::recompile(t.as_f64(), p, f)
}
extern "C" fn to_string(_c: *const ClosureHeader, t: JsThis) -> f64 {
    api::finish((|| {
        dispatch::require_object(t.as_f64())?;
        let scope = RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(t.as_f64());
        let source = scope.root_nanbox_f64(dispatch::get(&receiver, b"source")?);
        let source = scope.root_string_ptr(dispatch::to_string(&source)?);
        let flags = scope.root_nanbox_f64(dispatch::get(&receiver, b"flags")?);
        let flags = scope.root_string_ptr(dispatch::to_string(&flags)?);
        let slash = scope.root_string_ptr(crate::string::js_string_from_bytes(b"/".as_ptr(), 1));
        let result = scope.root_string_ptr(crate::string::js_string_concat(
            slash.get_raw_const_ptr(),
            source.get_raw_const_ptr(),
        ));
        result.set_raw_const_ptr(crate::string::js_string_concat(
            result.get_raw_const_ptr(),
            slash.get_raw_const_ptr(),
        ));
        Ok(crate::value::js_nanbox_string(
            crate::string::js_string_concat(result.get_raw_const_ptr(), flags.get_raw_const_ptr())
                as i64,
        ))
    })())
}
extern "C" fn match_one(c: *const ClosureHeader, t: JsThis, arg: f64) -> f64 {
    api::finish(crate::regex::perex_match_search::regexp_owned(
        crate::regex::perex_match_search::Operation::Match,
        t.as_f64(),
        arg,
        Some(boxed(c)),
    ))
}
extern "C" fn search(c: *const ClosureHeader, t: JsThis, arg: f64) -> f64 {
    api::finish(crate::regex::perex_match_search::regexp_owned(
        crate::regex::perex_match_search::Operation::Search,
        t.as_f64(),
        arg,
        Some(boxed(c)),
    ))
}
extern "C" fn match_all(c: *const ClosureHeader, t: JsThis, arg: f64) -> f64 {
    api::finish(native::match_all(boxed(c), t.as_f64(), arg))
}
extern "C" fn replace(c: *const ClosureHeader, t: JsThis, arg: f64, replacement: f64) -> f64 {
    api::finish(crate::regex::perex_replace::regexp_owned(
        t.as_f64(),
        arg,
        replacement,
        Some(boxed(c)),
    ))
}
extern "C" fn split(c: *const ClosureHeader, t: JsThis, arg: f64, limit: f64) -> f64 {
    api::finish(native::split(boxed(c), t.as_f64(), arg, limit))
}
extern "C" fn species(_c: *const ClosureHeader, t: JsThis) -> f64 {
    t.as_f64()
}
extern "C" fn escape(_c: *const ClosureHeader, _t: JsThis, arg: f64) -> f64 {
    crate::regex::js_regexp_escape(arg)
}
extern "C" fn iterator_next(c: *const ClosureHeader, t: JsThis, _arg: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(boxed(c));
    let receiver = scope.root_nanbox_f64(t.as_f64());
    if !crate::builtins::arithmetic::js_value_is_object(receiver.get_nanbox_f64()) {
        fail(b"RegExp String Iterator next called on incompatible receiver");
    }
    let object = crate::value::js_nanbox_get_pointer(receiver.get_nanbox_f64())
        as *mut crate::object::ObjectHeader;
    if unsafe { (*object).class_id } != crate::regex::REGEXP_STRING_ITERATOR_CLASS_ID {
        fail(b"RegExp String Iterator next called on incompatible receiver");
    }
    api::finish(crate::regex::match_all::next_owned(
        object,
        Some(owner.get_nanbox_f64()),
    ))
}
fn iterator_info() -> &'static JsFunctionInfo {
    unsafe { &*crate::fn_info!(iterator_next,1; with_declared(0),with_flags(FLAGS)) }
}
type Spec = (&'static str, &'static JsFunctionInfo, u32);
fn getter_specs() -> [Spec; 10] {
    unsafe {
        [
            (
                "dotAll",
                &*crate::fn_info!(dot_all,0;with_declared(0),with_flags(FLAGS)),
                0,
            ),
            (
                "flags",
                &*crate::fn_info!(flags,0;with_declared(0),with_flags(FLAGS)),
                0,
            ),
            (
                "global",
                &*crate::fn_info!(global,0;with_declared(0),with_flags(FLAGS)),
                0,
            ),
            (
                "hasIndices",
                &*crate::fn_info!(has_indices,0;with_declared(0),with_flags(FLAGS)),
                0,
            ),
            (
                "ignoreCase",
                &*crate::fn_info!(ignore_case,0;with_declared(0),with_flags(FLAGS)),
                0,
            ),
            (
                "multiline",
                &*crate::fn_info!(multiline,0;with_declared(0),with_flags(FLAGS)),
                0,
            ),
            (
                "source",
                &*crate::fn_info!(source,0;with_declared(0),with_flags(FLAGS)),
                0,
            ),
            (
                "sticky",
                &*crate::fn_info!(sticky,0;with_declared(0),with_flags(FLAGS)),
                0,
            ),
            (
                "unicode",
                &*crate::fn_info!(unicode,0;with_declared(0),with_flags(FLAGS)),
                0,
            ),
            (
                "unicodeSets",
                &*crate::fn_info!(unicode_sets,0;with_declared(0),with_flags(FLAGS)),
                0,
            ),
        ]
    }
}
fn method_specs() -> [Spec; 4] {
    unsafe {
        [
            (
                "exec",
                &*crate::fn_info!(exec,1;with_declared(1),with_flags(FLAGS)),
                1,
            ),
            (
                "compile",
                &*crate::fn_info!(compile,2;with_declared(2),with_flags(FLAGS)),
                2,
            ),
            (
                "toString",
                &*crate::fn_info!(to_string,0;with_declared(0),with_flags(FLAGS)),
                0,
            ),
            (
                "test",
                &*crate::fn_info!(test,1;with_declared(1),with_flags(FLAGS)),
                1,
            ),
        ]
    }
}
fn symbol_specs() -> [Spec; 5] {
    unsafe {
        [
            (
                "match",
                &*crate::fn_info!(match_one,1;with_declared(1),with_flags(FLAGS)),
                1,
            ),
            (
                "matchAll",
                &*crate::fn_info!(match_all,1;with_declared(1),with_flags(FLAGS)),
                1,
            ),
            (
                "replace",
                &*crate::fn_info!(replace,2;with_declared(2),with_flags(FLAGS)),
                2,
            ),
            (
                "search",
                &*crate::fn_info!(search,1;with_declared(1),with_flags(FLAGS)),
                1,
            ),
            (
                "split",
                &*crate::fn_info!(split,2;with_declared(2),with_flags(FLAGS)),
                2,
            ),
        ]
    }
}
fn species_info() -> &'static JsFunctionInfo {
    unsafe { &*crate::fn_info!(species,0;with_declared(0),with_flags(FLAGS)) }
}
fn escape_info() -> &'static JsFunctionInfo {
    unsafe { &*crate::fn_info!(escape,1;with_declared(1),with_flags(FLAGS)) }
}

fn legacy_constructor(owner: f64) -> f64 {
    owner_prototype(owner, 128)
}
fn legacy_get(c: *const ClosureHeader, slot: u32) -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(boxed(c));
    let constructor = scope.root_nanbox_f64(legacy_constructor(owner.get_nanbox_f64()));
    native::legacy_get(&constructor, slot)
}
macro_rules! legacy_getters {($( $name:ident=>$slot:literal ),* $(,)?)=>{$(
    extern "C" fn $name(c:*const ClosureHeader,_t:JsThis)->f64 {legacy_get(c,$slot)}
)*};}
legacy_getters! { input_get=>0,match_get=>1,paren_get=>2,left_get=>3,right_get=>4,
c1_get=>5,c2_get=>6,c3_get=>7,c4_get=>8,c5_get=>9,c6_get=>10,c7_get=>11,c8_get=>12,c9_get=>13 }
extern "C" fn input_set(c: *const ClosureHeader, _t: JsThis, value: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(boxed(c));
    let value = scope.root_nanbox_f64(value);
    let constructor = scope.root_nanbox_f64(legacy_constructor(owner.get_nanbox_f64()));
    native::legacy_set(&constructor, value.get_nanbox_f64());
    f64::from_bits(TAG_UNDEFINED)
}
// Annex B setters other than input/$_ intentionally ignore their arguments.
// The pinned Node26 oracle verifies no coercion and no mutation, including throws.
extern "C" fn legacy_set_noop(_c: *const ClosureHeader, _t: JsThis, _v: f64) -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}
fn legacy_specs() -> [(
    &'static str,
    &'static JsFunctionInfo,
    &'static JsFunctionInfo,
); 19] {
    macro_rules! entry {
        ($name:literal,$getter:ident,$setter:ident) => {
            (
                $name,
                unsafe { &*crate::fn_info!($getter,0;with_declared(0),with_flags(FLAGS)) },
                unsafe { &*crate::fn_info!($setter,1;with_declared(1),with_flags(FLAGS)) },
            )
        };
    }
    [
        entry!("input", input_get, input_set),
        entry!("$_", input_get, input_set),
        entry!("lastMatch", match_get, legacy_set_noop),
        entry!("$&", match_get, legacy_set_noop),
        entry!("lastParen", paren_get, legacy_set_noop),
        entry!("$+", paren_get, legacy_set_noop),
        entry!("leftContext", left_get, legacy_set_noop),
        entry!("$`", left_get, legacy_set_noop),
        entry!("rightContext", right_get, legacy_set_noop),
        entry!("$'", right_get, legacy_set_noop),
        entry!("$1", c1_get, legacy_set_noop),
        entry!("$2", c2_get, legacy_set_noop),
        entry!("$3", c3_get, legacy_set_noop),
        entry!("$4", c4_get, legacy_set_noop),
        entry!("$5", c5_get, legacy_set_noop),
        entry!("$6", c6_get, legacy_set_noop),
        entry!("$7", c7_get, legacy_set_noop),
        entry!("$8", c8_get, legacy_set_noop),
        entry!("$9", c9_get, legacy_set_noop),
    ]
}
pub(crate) fn is_method_info(info: &JsFunctionInfo) -> bool {
    getter_specs()
        .iter()
        .chain(method_specs().iter())
        .chain(symbol_specs().iter())
        .any(|(_, candidate, _)| std::ptr::eq(*candidate, info))
        || [iterator_info(), species_info(), escape_info()]
            .iter()
            .any(|candidate| std::ptr::eq(*candidate, info))
        || legacy_specs()
            .iter()
            .any(|(_, g, s)| std::ptr::eq(*g, info) || std::ptr::eq(*s, info))
}

fn define_accessor(target: u64, key: f64, getter: f64, setter: f64) {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_u64(target);
    let key = scope.root_nanbox_f64(key);
    let getter = scope.root_nanbox_f64(getter);
    let setter = scope.root_nanbox_f64(setter);
    let descriptor = scope.root_nanbox_f64(boxed(crate::object::js_object_alloc_null_proto(0, 0)));
    for (name, value) in [
        ("get", getter.get_nanbox_u64()),
        ("set", setter.get_nanbox_u64()),
        ("enumerable", crate::value::TAG_FALSE),
        ("configurable", crate::value::TAG_TRUE),
    ] {
        define_data(descriptor.get_nanbox_u64(), name, value, true, true, true);
    }
    crate::object::js_object_define_property(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        descriptor.get_nanbox_f64(),
    );
}
fn key(name: &str) -> f64 {
    text(name)
}
fn symbol(name: &str) -> f64 {
    boxed(crate::symbol::well_known_symbol(name))
}
fn define_symbol(target: u64, name: &str, value: f64, writable: bool) {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_u64(target);
    let value = scope.root_nanbox_f64(value);
    let key = scope.root_nanbox_f64(symbol(name));
    let descriptor = scope.root_nanbox_f64(boxed(crate::object::js_object_alloc_null_proto(0, 0)));
    for (name, bits) in [
        ("value", value.get_nanbox_u64()),
        ("writable", JSValue::bool(writable).bits()),
        ("enumerable", crate::value::TAG_FALSE),
        ("configurable", crate::value::TAG_TRUE),
    ] {
        define_data(descriptor.get_nanbox_u64(), name, bits, true, true, true);
    }
    crate::object::js_object_define_property(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        descriptor.get_nanbox_f64(),
    );
}
fn install_method(target: u64, function_proto: u64, spec: Spec) {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_u64(target);
    let function_proto = scope.root_nanbox_u64(function_proto);
    let function = scope.root_nanbox_f64(factory_function(
        spec.0,
        spec.1,
        spec.2,
        false,
        function_proto.get_nanbox_u64(),
    ));
    define_data(
        target.get_nanbox_u64(),
        spec.0,
        function.get_nanbox_u64(),
        true,
        false,
        true,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_regexp_constructor_new_v1(
    function_proto: u64,
    regexp_proto: u64,
) -> HostObjectResult {
    let scope = RuntimeHandleScope::new();
    let function_proto = scope.root_nanbox_u64(function_proto);
    let prototype = scope.root_nanbox_u64(regexp_proto);
    completion(protected(|| {
        assert!(crate::gc::host_active());
        let constructor = scope.root_raw_mut_ptr(
            global_this_tables::alloc_builtin_constructor_with_extra_captures(Identity::RegExp, 1),
        );
        crate::closure::closure_set_static_prototype(
            constructor.get_raw_mut_ptr::<ClosureHeader>() as usize,
            function_proto.get_nanbox_u64(),
        );
        crate::object::native_module::set_bound_native_closure_metadata(
            constructor.get_raw_mut_ptr(),
            "RegExp",
            2,
        );
        let constructor =
            scope.root_nanbox_f64(boxed(constructor.get_raw_mut_ptr::<ClosureHeader>()));
        native::legacy_initialize(&constructor);
        define_data(
            constructor.get_nanbox_u64(),
            "length",
            2.0f64.to_bits(),
            false,
            false,
            true,
        );
        let name = scope.root_nanbox_f64(text("RegExp"));
        define_data(
            constructor.get_nanbox_u64(),
            "name",
            name.get_nanbox_u64(),
            false,
            false,
            true,
        );
        define_data(
            constructor.get_nanbox_u64(),
            "prototype",
            prototype.get_nanbox_u64(),
            false,
            false,
            false,
        );
        define_data(
            prototype.get_nanbox_u64(),
            "constructor",
            constructor.get_nanbox_u64(),
            true,
            false,
            true,
        );
        install_method(
            prototype.get_nanbox_u64(),
            function_proto.get_nanbox_u64(),
            method_specs()[0],
        );
        for (name, info, _) in getter_specs() {
            let getter = scope.root_nanbox_f64(factory_function(
                &format!("get {name}"),
                info,
                0,
                false,
                function_proto.get_nanbox_u64(),
            ));
            let key = scope.root_nanbox_f64(key(name));
            define_accessor(
                prototype.get_nanbox_u64(),
                key.get_nanbox_f64(),
                getter.get_nanbox_f64(),
                f64::from_bits(TAG_UNDEFINED),
            );
        }
        for spec in method_specs().into_iter().skip(1) {
            install_method(
                prototype.get_nanbox_u64(),
                function_proto.get_nanbox_u64(),
                spec,
            );
        }
        for (name, info, length) in symbol_specs() {
            let function = scope.root_nanbox_f64(factory_function(
                &format!("[Symbol.{name}]"),
                info,
                length,
                false,
                function_proto.get_nanbox_u64(),
            ));
            define_symbol(
                prototype.get_nanbox_u64(),
                name,
                function.get_nanbox_f64(),
                true,
            );
        }
        for (name, get, set) in legacy_specs() {
            let getter = scope.root_nanbox_f64(factory_function(
                &format!("get {name}"),
                get,
                0,
                false,
                function_proto.get_nanbox_u64(),
            ));
            let setter = scope.root_nanbox_f64(factory_function(
                &format!("set {name}"),
                set,
                1,
                false,
                function_proto.get_nanbox_u64(),
            ));
            let key = scope.root_nanbox_f64(key(name));
            define_accessor(
                constructor.get_nanbox_u64(),
                key.get_nanbox_f64(),
                getter.get_nanbox_f64(),
                setter.get_nanbox_f64(),
            );
        }
        let getter = scope.root_nanbox_f64(factory_function(
            "get [Symbol.species]",
            species_info(),
            0,
            false,
            function_proto.get_nanbox_u64(),
        ));
        let key = scope.root_nanbox_f64(symbol("species"));
        define_accessor(
            constructor.get_nanbox_u64(),
            key.get_nanbox_f64(),
            getter.get_nanbox_f64(),
            f64::from_bits(TAG_UNDEFINED),
        );
        install_method(
            constructor.get_nanbox_u64(),
            function_proto.get_nanbox_u64(),
            ("escape", escape_info(), 1),
        );
        constructor.get_nanbox_f64()
    }))
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_regexp_iterator_prototype_new_v1(
    iterator_proto: u64,
    function_proto: u64,
) -> HostObjectResult {
    let scope = RuntimeHandleScope::new();
    let parent = scope.root_nanbox_u64(iterator_proto);
    let function_proto = scope.root_nanbox_u64(function_proto);
    completion(protected(|| {
        assert!(crate::gc::host_active());
        let prototype =
            scope.root_nanbox_f64(boxed(crate::object::js_object_alloc_null_proto(0, 0)));
        crate::object::prototype_chain::object_set_static_prototype(
            crate::value::js_nanbox_get_pointer(prototype.get_nanbox_f64()) as usize,
            parent.get_nanbox_u64(),
        );
        install_method(
            prototype.get_nanbox_u64(),
            function_proto.get_nanbox_u64(),
            ("next", iterator_info(), 0),
        );
        let tag = scope.root_nanbox_f64(text("RegExp String Iterator"));
        define_symbol(
            prototype.get_nanbox_u64(),
            "toStringTag",
            tag.get_nanbox_f64(),
            false,
        );
        prototype.get_nanbox_f64()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn regexp_native_declarations_are_exact_immutable_records() {
        let getters = getter_specs();
        let methods = method_specs();
        let symbols = symbol_specs();
        assert_eq!(
            getters.iter().map(|s| s.0).collect::<Vec<_>>(),
            [
                "dotAll",
                "flags",
                "global",
                "hasIndices",
                "ignoreCase",
                "multiline",
                "source",
                "sticky",
                "unicode",
                "unicodeSets"
            ]
        );
        assert_eq!(
            methods.iter().map(|s| s.0).collect::<Vec<_>>(),
            ["exec", "compile", "toString", "test"]
        );
        assert_eq!(
            symbols.iter().map(|s| s.0).collect::<Vec<_>>(),
            ["match", "matchAll", "replace", "search", "split"]
        );
        for (_, info, _) in getters.iter().chain(methods.iter()).chain(symbols.iter()) {
            assert_eq!(info.flags & FLAGS, FLAGS);
            assert!(is_method_info(info));
            let copied = **info;
            assert!(
                !is_method_info(&copied),
                "A copied body record is not an admitted declaration"
            );
        }
        let legacy = legacy_specs();
        assert_eq!(legacy.len(), 19);
        for (_, get, set) in legacy {
            assert_eq!(get.params, 0);
            assert_eq!(set.params, 1);
            assert!(is_method_info(get));
            assert!(is_method_info(set));
            let copy = *set;
            assert!(!is_method_info(&copy));
        }
        assert!(is_method_info(iterator_info()));
        assert!(is_method_info(species_info()));
        assert!(is_method_info(escape_info()));
        assert_eq!(constructor_info().params, 2);
        assert_eq!(
            constructor_info().flags & crate::closure::FN_NON_CONSTRUCTOR,
            0
        );
        assert_eq!(
            constructor_info().flags & crate::closure::FN_STRICT,
            crate::closure::FN_STRICT
        );
    }
}
