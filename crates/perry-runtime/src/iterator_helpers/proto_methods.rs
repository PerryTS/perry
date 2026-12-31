//! The helper methods of `%Iterator.prototype%` (ES2025 §27.1.4.2-12) as
//! real builtin functions, and the method-call fast path that runs them only
//! when the receiver would resolve the builtin itself.

use super::{
    OP_DROP, OP_FILTER, OP_FLATMAP, OP_MAP, OP_TAKE, call, call_back, close_normal, close_quietly,
    drain_to_array, get, get_iterator_direct, helper_step, new_helper, range_error, truthy,
    type_error, undefined,
};
use crate::closure::{ClosureHeader, JsThis, is_closure_ptr};
use crate::gc::RuntimeHandleScope;
use crate::object::ObjectHeader;
use crate::value::{JSValue, TAG_FALSE, TAG_TRUE, js_nanbox_get_pointer, js_nanbox_pointer};
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Method {
    Map,
    Filter,
    Take,
    Drop,
    FlatMap,
    Reduce,
    ToArray,
    ForEach,
    Some,
    Every,
    Find,
    Join,
    Includes,
}

const METHODS: [Method; 13] = [
    Method::Map,
    Method::Filter,
    Method::Take,
    Method::Drop,
    Method::FlatMap,
    Method::Reduce,
    Method::ToArray,
    Method::ForEach,
    Method::Some,
    Method::Every,
    Method::Find,
    Method::Join,
    Method::Includes,
];

macro_rules! method_thunks {
    ($($method:ident => $thunk:ident),* $(,)?) => {
        impl Method {
            fn code(self) -> *const u8 {
                match self {
                    $(Method::$method => $thunk as *const u8,)*
                }
            }
        }
    };
}

/// The call's arguments, taken in place.
unsafe fn arg_slice<'a>(args: *const f64, len: usize) -> &'a [f64] {
    if args.is_null() || len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(args, len)
    }
}

/// `Iterator.prototype` helper `Map`: [`run_iterator_method`].
unsafe extern "C" fn map_thunk(
    _closure: *const ClosureHeader,
    this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    run_iterator_method(Method::Map, this.as_f64(), arg_slice(args, len))
}

/// `Iterator.prototype` helper `Filter`: [`run_iterator_method`].
unsafe extern "C" fn filter_thunk(
    _closure: *const ClosureHeader,
    this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    run_iterator_method(Method::Filter, this.as_f64(), arg_slice(args, len))
}

/// `Iterator.prototype` helper `Take`: [`run_iterator_method`].
unsafe extern "C" fn take_thunk(
    _closure: *const ClosureHeader,
    this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    run_iterator_method(Method::Take, this.as_f64(), arg_slice(args, len))
}

/// `Iterator.prototype` helper `Drop`: [`run_iterator_method`].
unsafe extern "C" fn drop_thunk(
    _closure: *const ClosureHeader,
    this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    run_iterator_method(Method::Drop, this.as_f64(), arg_slice(args, len))
}

/// `Iterator.prototype` helper `FlatMap`: [`run_iterator_method`].
unsafe extern "C" fn flat_map_thunk(
    _closure: *const ClosureHeader,
    this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    run_iterator_method(Method::FlatMap, this.as_f64(), arg_slice(args, len))
}

/// `Iterator.prototype` helper `Reduce`: [`run_iterator_method`].
unsafe extern "C" fn reduce_thunk(
    _closure: *const ClosureHeader,
    this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    run_iterator_method(Method::Reduce, this.as_f64(), arg_slice(args, len))
}

/// `Iterator.prototype` helper `ToArray`: [`run_iterator_method`].
unsafe extern "C" fn to_array_thunk(
    _closure: *const ClosureHeader,
    this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    run_iterator_method(Method::ToArray, this.as_f64(), arg_slice(args, len))
}

/// `Iterator.prototype` helper `ForEach`: [`run_iterator_method`].
unsafe extern "C" fn for_each_thunk(
    _closure: *const ClosureHeader,
    this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    run_iterator_method(Method::ForEach, this.as_f64(), arg_slice(args, len))
}

/// `Iterator.prototype` helper `Some`: [`run_iterator_method`].
unsafe extern "C" fn some_thunk(
    _closure: *const ClosureHeader,
    this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    run_iterator_method(Method::Some, this.as_f64(), arg_slice(args, len))
}

/// `Iterator.prototype` helper `Every`: [`run_iterator_method`].
unsafe extern "C" fn every_thunk(
    _closure: *const ClosureHeader,
    this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    run_iterator_method(Method::Every, this.as_f64(), arg_slice(args, len))
}

/// `Iterator.prototype` helper `Find`: [`run_iterator_method`].
unsafe extern "C" fn find_thunk(
    _closure: *const ClosureHeader,
    this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    run_iterator_method(Method::Find, this.as_f64(), arg_slice(args, len))
}

/// `Iterator.prototype` helper `Join`: [`run_iterator_method`].
unsafe extern "C" fn join_thunk(
    _closure: *const ClosureHeader,
    this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    run_iterator_method(Method::Join, this.as_f64(), arg_slice(args, len))
}

/// `Iterator.prototype` helper `Includes`: [`run_iterator_method`].
unsafe extern "C" fn includes_thunk(
    _closure: *const ClosureHeader,
    this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    run_iterator_method(Method::Includes, this.as_f64(), arg_slice(args, len))
}

method_thunks!(
    Map => map_thunk,
    Filter => filter_thunk,
    Take => take_thunk,
    Drop => drop_thunk,
    FlatMap => flat_map_thunk,
    Reduce => reduce_thunk,
    ToArray => to_array_thunk,
    ForEach => for_each_thunk,
    Some => some_thunk,
    Every => every_thunk,
    Find => find_thunk,
    Join => join_thunk,
    Includes => includes_thunk,
);

impl Method {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        METHODS.into_iter().find(|m| m.name() == name)
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Method::Map => "map",
            Method::Filter => "filter",
            Method::Take => "take",
            Method::Drop => "drop",
            Method::FlatMap => "flatMap",
            Method::Reduce => "reduce",
            Method::ToArray => "toArray",
            Method::ForEach => "forEach",
            Method::Some => "some",
            Method::Every => "every",
            Method::Find => "find",
            Method::Join => "join",
            Method::Includes => "includes",
        }
    }

    /// The method's function record: `Iterator.prototype.<name>` in the realm.
    fn info(self) -> *const crate::closure::JsFunctionInfo {
        match self {
            Method::Map => crate::fn_info!(#[realm("%IteratorPrototype%.map")] export native_args crate::iterator_helpers::proto_methods::map_thunk, 1; with_flags(crate::closure::FN_BUILTIN)),
            Method::Filter => crate::fn_info!(#[realm("%IteratorPrototype%.filter")] export native_args crate::iterator_helpers::proto_methods::filter_thunk, 1; with_flags(crate::closure::FN_BUILTIN)),
            Method::Take => crate::fn_info!(#[realm("%IteratorPrototype%.take")] export native_args crate::iterator_helpers::proto_methods::take_thunk, 1; with_flags(crate::closure::FN_BUILTIN)),
            Method::Drop => crate::fn_info!(#[realm("%IteratorPrototype%.drop")] export native_args crate::iterator_helpers::proto_methods::drop_thunk, 1; with_flags(crate::closure::FN_BUILTIN)),
            Method::FlatMap => crate::fn_info!(#[realm("%IteratorPrototype%.flatMap")] export native_args crate::iterator_helpers::proto_methods::flat_map_thunk, 1; with_flags(crate::closure::FN_BUILTIN)),
            Method::Reduce => crate::fn_info!(#[realm("%IteratorPrototype%.reduce")] export native_args crate::iterator_helpers::proto_methods::reduce_thunk, 1; with_flags(crate::closure::FN_BUILTIN)),
            Method::ToArray => crate::fn_info!(#[realm("%IteratorPrototype%.toArray")] export native_args crate::iterator_helpers::proto_methods::to_array_thunk, 1; with_flags(crate::closure::FN_BUILTIN)),
            Method::ForEach => crate::fn_info!(#[realm("%IteratorPrototype%.forEach")] export native_args crate::iterator_helpers::proto_methods::for_each_thunk, 1; with_flags(crate::closure::FN_BUILTIN)),
            Method::Some => crate::fn_info!(#[realm("%IteratorPrototype%.some")] export native_args crate::iterator_helpers::proto_methods::some_thunk, 1; with_flags(crate::closure::FN_BUILTIN)),
            Method::Every => crate::fn_info!(#[realm("%IteratorPrototype%.every")] export native_args crate::iterator_helpers::proto_methods::every_thunk, 1; with_flags(crate::closure::FN_BUILTIN)),
            Method::Find => crate::fn_info!(#[realm("%IteratorPrototype%.find")] export native_args crate::iterator_helpers::proto_methods::find_thunk, 1; with_flags(crate::closure::FN_BUILTIN)),
            Method::Join => crate::fn_info!(#[realm("%IteratorPrototype%.join")] export native_args crate::iterator_helpers::proto_methods::join_thunk, 1; with_flags(crate::closure::FN_BUILTIN)),
            Method::Includes => crate::fn_info!(#[realm("%IteratorPrototype%.includes")] export native_args crate::iterator_helpers::proto_methods::includes_thunk, 1; with_flags(crate::closure::FN_BUILTIN)),
        }
    }

    fn length(self) -> u32 {
        (self != Method::ToArray) as u32
    }

    /// Is `value` this method's builtin function object?
    pub(crate) unsafe fn is_builtin(self, value: f64) -> bool {
        let p = js_nanbox_get_pointer(value) as *const ClosureHeader;
        JSValue::from_bits(value.to_bits()).is_pointer()
            && is_closure_ptr(p as usize)
            && (*p).code() == self.code()
    }
}

/// Install the helper methods on a newly built `%Iterator.prototype%`, and
/// `return` on `%IteratorHelperPrototype%`. Part of the tower's birth keys:
/// every tower gets the same keys, none of them a protocol method.
pub(crate) fn install_prototype_methods(
    iterator_proto: *mut ObjectHeader,
    helper_proto: *mut ObjectHeader,
) {
    for m in METHODS {
        crate::object::global_this::install_proto_method(
            iterator_proto,
            m.name(),
            m.info(),
            m.length(),
        );
    }
    crate::object::global_this::install_proto_method(
        helper_proto,
        "return",
        crate::fn_info!(#[realm("%IteratorHelperPrototype%.return")] export crate::iterator_helpers::proto_methods::helper_return_thunk, 0; with_flags(crate::closure::FN_BUILTIN)),
        0,
    );
}

extern "C" fn helper_return_thunk(_closure: *const ClosureHeader, this: JsThis) -> f64 {
    let this = this.as_f64();
    let p = js_nanbox_get_pointer(this) as usize;
    if !super::statics::is_js_object(this)
        || !super::is_iterator_helper_addr(p)
        || !unsafe { super::is_helper_op(this) }
    {
        type_error("Iterator Helper.prototype.return called on incompatible receiver");
    }
    unsafe { super::helper_return(p as *mut ObjectHeader) }
}

/// `Iterator.prototype.<m>` called with `this` and `args`.
unsafe fn run_iterator_method(m: Method, this: f64, args: &[f64]) -> f64 {
    if !super::statics::is_js_object(this) {
        type_error(&format!(
            "Iterator.prototype.{} called on non-object",
            m.name()
        ));
    }
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let arg0 = scope.root_nanbox_f64(args.first().copied().unwrap_or_else(undefined));
    let initial = args.get(1).map(|v| scope.root_nanbox_f64(*v));
    match m {
        Method::ToArray => drain_to_array(get_iterator_direct(this.get_nanbox_f64())),
        Method::Join => join(this.get_nanbox_f64(), arg0.get_nanbox_f64()),
        Method::Includes => {
            let skipped = args.get(1).copied().unwrap_or_else(undefined);
            includes(this.get_nanbox_f64(), arg0.get_nanbox_f64(), skipped)
        }
        Method::Take | Method::Drop => {
            let limit = to_limit(this.get_nanbox_f64(), arg0.get_nanbox_f64());
            let op = if m == Method::Take { OP_TAKE } else { OP_DROP };
            new_helper(op, get_iterator_direct(this.get_nanbox_f64()), limit)
        }
        Method::Map | Method::Filter | Method::FlatMap => {
            require_callable(this.get_nanbox_f64(), arg0.get_nanbox_f64());
            let op = match m {
                Method::Map => OP_MAP,
                Method::Filter => OP_FILTER,
                _ => OP_FLATMAP,
            };
            let iterated = get_iterator_direct(this.get_nanbox_f64());
            new_helper(op, iterated, arg0.get_nanbox_f64())
        }
        _ => {
            require_callable(this.get_nanbox_f64(), arg0.get_nanbox_f64());
            let iterated = scope.root_nanbox_f64(get_iterator_direct(this.get_nanbox_f64()));
            let initial = initial.map(|v| v.get_nanbox_f64());
            terminal(m, &iterated, arg0.get_nanbox_f64(), initial)
        }
    }
}

/// `Iterator.prototype.join`: stringify each yielded value, omitting nullish
/// values while retaining their separators, and close the iterator on throws.
unsafe fn join(this: f64, separator: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let separator = scope.root_nanbox_f64(separator);
    let separator = if JSValue::from_bits(separator.get_nanbox_f64().to_bits()).is_undefined() {
        crate::js_nanbox_string(crate::string::js_string_from_bytes(b",".as_ptr(), 1) as i64)
    } else {
        match crate::exception::catch_thrown(|| {
            let ptr = crate::value::js_jsvalue_to_string_coerce(separator.get_nanbox_f64());
            crate::js_nanbox_string(ptr as i64)
        }) {
            Ok(value) => value,
            Err(error) => {
                let error = error.root(&scope);
                close_this_quietly(this.get_nanbox_f64());
                crate::exception::rethrow_caught(error.caught());
            }
        }
    };
    let separator = scope.root_nanbox_f64(separator);
    let iterated = scope.root_nanbox_f64(get_iterator_direct(this.get_nanbox_f64()));
    let mut result = Vec::new();
    let mut separator_bytes = Vec::new();
    crate::string::with_string_value_bytes(separator.get_nanbox_f64(), |bytes| {
        separator_bytes.extend_from_slice(bytes)
    });
    let first = Cell::new(true);
    let close = Cell::new(false);
    let completion = crate::exception::catch_thrown(|| {
        loop {
            close.set(false);
            let Some(value) = helper_step(iterated.get_nanbox_f64()) else {
                return crate::js_nanbox_string(crate::string::js_string_from_bytes(
                    result.as_ptr(),
                    result.len() as u32,
                ) as i64);
            };
            close.set(true);
            let step_scope = RuntimeHandleScope::new();
            let value = step_scope.root_nanbox_f64(value);
            if !first.replace(false) {
                result.extend_from_slice(&separator_bytes);
            }
            let jsval = JSValue::from_bits(value.get_nanbox_f64().to_bits());
            if !jsval.is_null() && !jsval.is_undefined() {
                let string = crate::value::js_jsvalue_to_string_coerce(value.get_nanbox_f64());
                let string = step_scope.root_nanbox_f64(crate::js_nanbox_string(string as i64));
                crate::string::with_string_value_bytes(string.get_nanbox_f64(), |bytes| {
                    result.extend_from_slice(bytes)
                });
            }
        }
    });
    match completion {
        Ok(value) => value,
        Err(error) => {
            let error = error.root(&scope);
            if close.get() {
                close_quietly(iterated.get_nanbox_f64());
            }
            crate::exception::rethrow_caught(error.caught())
        }
    }
}

/// `Iterator.prototype.includes` uses SameValueZero and consumes the iterator
/// even when a positive skip count exceeds its length.
unsafe fn includes(this: f64, search: f64, skipped_elements: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let search = scope.root_nanbox_f64(search);
    let skipped_elements = scope.root_nanbox_f64(skipped_elements);
    let raw = skipped_elements.get_nanbox_f64();
    let number = JSValue::from_bits(raw.to_bits());
    let to_skip = if number.is_undefined() {
        0.0
    } else if number.is_number() {
        let value = raw;
        if !(value.is_infinite() || (value.is_finite() && value.trunc() == value)) {
            close_this_quietly(this.get_nanbox_f64());
            type_error("skippedElements must be an integer or infinity");
        }
        if value < 0.0 || value.is_finite() && value > 9_007_199_254_740_991.0 {
            close_this_quietly(this.get_nanbox_f64());
            range_error("skippedElements is out of range");
        }
        value
    } else {
        close_this_quietly(this.get_nanbox_f64());
        type_error("skippedElements must be an integer or infinity");
    };
    let iterated = scope.root_nanbox_f64(get_iterator_direct(this.get_nanbox_f64()));
    let mut skipped = 0.0;
    let close = Cell::new(false);
    let completion = crate::exception::catch_thrown(|| {
        loop {
            close.set(false);
            let Some(value) = helper_step(iterated.get_nanbox_f64()) else {
                return f64::from_bits(TAG_FALSE);
            };
            close.set(true);
            let step_scope = RuntimeHandleScope::new();
            let value = step_scope.root_nanbox_f64(value);
            if skipped < to_skip {
                skipped += 1.0;
                continue;
            }
            if crate::value::js_jsvalue_same_value_zero(
                value.get_nanbox_f64(),
                search.get_nanbox_f64(),
            ) != 0
            {
                close.set(false);
                close_normal(iterated.get_nanbox_f64());
                return f64::from_bits(TAG_TRUE);
            }
        }
    });
    match completion {
        Ok(value) => value,
        Err(error) => {
            let error = error.root(&scope);
            if close.get() {
                close_quietly(iterated.get_nanbox_f64());
            }
            crate::exception::rethrow_caught(error.caught())
        }
    }
}

/// A non-callable callback is a TypeError after closing `this` (the
/// argument-validation step closes the underlying iterator).
unsafe fn require_callable(this: f64, callback: f64) {
    if !crate::object::value_is_callable(callback) {
        close_this_quietly(this);
        type_error("Iterator helper callback is not a function");
    }
}

/// IteratorClose on the not-yet-direct `this` record.
unsafe fn close_this_quietly(this: f64) {
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let _ = crate::exception::catch_js_throw(|| {
        let ret = get(this.get_nanbox_f64(), b"return");
        if crate::object::value_is_callable(ret) {
            call(ret, this.get_nanbox_f64(), &[]);
        }
    });
}

/// take/drop limit: ToNumber, NaN or negative is a RangeError, Infinity is
/// allowed; every failure closes `this` first.
unsafe fn to_limit(this: f64, limit: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let n = match crate::exception::catch_thrown(|| crate::builtins::js_number_coerce(limit)) {
        Ok(n) => n,
        Err(error) => {
            let error = error.root(&scope);
            close_this_quietly(this.get_nanbox_f64());
            crate::exception::rethrow_caught(error.caught());
        }
    };
    let n = n.trunc() + 0.0;
    if n.is_nan() || n < 0.0 {
        close_this_quietly(this.get_nanbox_f64());
        range_error("Iterator limit must be a non-negative number");
    }
    n
}

/// reduce/forEach/some/every/find over `iterated`. A callback's throw closes
/// the iterator; a short-circuit closes it normally.
unsafe fn terminal(
    m: Method,
    iterated: &crate::gc::RuntimeHandle<'_>,
    callback: f64,
    initial: Option<f64>,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback);
    let it = || iterated.get_nanbox_f64();
    let close = Cell::new(false);
    let result = crate::exception::catch_thrown(|| {
        let mut counter = 0.0;
        let acc = scope.root_nanbox_f64(undefined());
        if m == Method::Reduce {
            match initial {
                Some(v) => acc.set_nanbox_f64(v),
                None => {
                    let Some(first) = helper_step(it()) else {
                        type_error("Reduce of empty iterator with no initial value");
                    };
                    acc.set_nanbox_f64(first);
                    counter = 1.0;
                }
            }
        }
        loop {
            close.set(false);
            let Some(value) = helper_step(it()) else {
                return match m {
                    Method::Reduce => acc.get_nanbox_f64(),
                    Method::Some => f64::from_bits(TAG_FALSE),
                    Method::Every => f64::from_bits(TAG_TRUE),
                    _ => undefined(),
                };
            };
            close.set(true);
            let step_scope = RuntimeHandleScope::new();
            let value = step_scope.root_nanbox_f64(value);
            let args = [value.get_nanbox_f64(), counter];
            counter += 1.0;
            if m == Method::Reduce {
                let next = [acc.get_nanbox_f64(), args[0], args[1]];
                acc.set_nanbox_f64(call_back(callback.get_nanbox_f64(), &next));
                continue;
            }
            let answer = call_back(callback.get_nanbox_f64(), &args);
            let stop = match m {
                Method::Some | Method::Find => truthy(answer),
                Method::Every => !truthy(answer),
                _ => false,
            };
            if stop {
                close.set(false);
                close_normal(it());
                return match m {
                    Method::Some => f64::from_bits(TAG_TRUE),
                    Method::Every => f64::from_bits(TAG_FALSE),
                    _ => value.get_nanbox_f64(),
                };
            }
        }
    });
    match result {
        Ok(value) => value,
        Err(error) => {
            let error = error.root(&scope);
            if close.get() {
                close_quietly(it());
            }
            crate::exception::rethrow_caught(error.caught())
        }
    }
}

/// Is `name` one of the iterator-helper method names?
pub fn is_iterator_helper_method(name: &str) -> bool {
    Method::from_name(name).is_some()
}

/// A method call `receiver.<name>(args)` for a helper name. Runs the builtin
/// only when `receiver[name]` IS the builtin, so overrides on the instance,
/// a subclass or `Iterator.prototype` are honoured. A different callable is
/// called when `claim_overrides` (the receiver's class-id dispatcher would
/// not find it) and otherwise left to the caller (`None`).
unsafe fn call_resolved(
    receiver: f64,
    m: Method,
    args_ptr: *const f64,
    args_len: usize,
    claim_overrides: bool,
) -> Option<f64> {
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let args = scope.root_nanbox_f64_slice(if args_ptr.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts(args_ptr, args_len)
    });
    let name = m.name().as_bytes();
    let method = scope.root_nanbox_f64(get(receiver.get_nanbox_f64(), name));
    let args = RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
    if m.is_builtin(method.get_nanbox_f64()) {
        return Some(run_iterator_method(m, receiver.get_nanbox_f64(), &args));
    }
    if claim_overrides && crate::object::value_is_callable(method.get_nanbox_f64()) {
        return Some(call(
            method.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
            &args,
        ));
    }
    None
}

/// #2874: a helper name called on an ordinary object that inherits it (a
/// generator, an `Iterator` subclass instance). `has_own_field` keeps the
/// caller's own-method precedence. `None` falls through to ordinary method lookup.
pub(crate) unsafe fn maybe_dispatch_helper_on_iterator(
    obj: *mut ObjectHeader,
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
    has_own_field: bool,
) -> Option<f64> {
    if has_own_field {
        return None;
    }
    let m = Method::from_name(method_name)?;
    call_resolved(js_nanbox_pointer(obj as i64), m, args_ptr, args_len, false)
}

/// #9068: a helper name called on a runtime builtin iterator (array, Map,
/// Set, String, RegExp-string, helper), whose class-id dispatchers only
/// implement the protocol methods.
pub(crate) unsafe fn maybe_dispatch_helper_on_builtin_iterator(
    obj: *mut ObjectHeader,
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let m = Method::from_name(method_name)?;
    call_resolved(js_nanbox_pointer(obj as i64), m, args_ptr, args_len, true)
}

/// Dispatch a method call on a helper iterator object. `args_ptr`/`args_len`
/// carry the NaN-boxed call arguments.
pub(crate) unsafe fn dispatch_iterator_helper_method(
    obj: *mut ObjectHeader,
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    let receiver = js_nanbox_pointer(obj as i64);
    if !super::is_helper_op(receiver) && !matches!(method_name, "Symbol.iterator" | "@@iterator") {
        // An `Iterator.from` wrapper: its methods are ordinary properties.
        return call_named(receiver, method_name, args_ptr, args_len);
    }
    match method_name {
        // #9019: an own `next` assigned onto the helper instance wins over
        // the builtin advance, exactly as on the Map/Set path.
        "next" => {
            if let Some(result) =
                crate::object::call_overridden_iterator_next(obj, super::ITERATOR_HELPER_CLASS_ID)
            {
                return result;
            }
            super::helper_next(obj)
        }
        "Symbol.iterator" | "@@iterator" => js_nanbox_pointer(obj as i64),
        "return" => super::helper_return(obj),
        _ => match Method::from_name(method_name) {
            Some(m) => call_resolved(receiver, m, args_ptr, args_len, true)
                .unwrap_or_else(|| type_error(&format!("{method_name} is not a function"))),
            None => call_named(receiver, method_name, args_ptr, args_len),
        },
    }
}

/// `receiver[name](...args)` by ordinary property lookup.
unsafe fn call_named(receiver: f64, name: &str, args_ptr: *const f64, args_len: usize) -> f64 {
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let args = scope.root_nanbox_f64_slice(if args_ptr.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts(args_ptr, args_len)
    });
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let key = f64::from_bits(crate::js_nanbox_string(key as i64).to_bits());
    let method =
        crate::proxy::js_reflect_get(receiver.get_nanbox_f64(), key, receiver.get_nanbox_f64());
    if !crate::object::value_is_callable(method) {
        type_error(&format!("{name} is not a function"));
    }
    let args = RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
    call(method, receiver.get_nanbox_f64(), &args)
}
