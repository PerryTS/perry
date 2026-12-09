//! RegExpExec: observable method lookup, JS overrides and the one builtin
//! Perex matcher. Never retain a subject/program view across user code.
use super::perex_api as api;
use super::perex_memory::MemoryBudget;
use super::perex_runtime::{self as host, EngineError};
use super::RegExpHeader;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::string::StringHeader;
use crate::value::{js_nanbox_pointer, js_nanbox_string, TAG_NULL};
use perex::Budget;

pub(crate) enum ExecResult {
    Builtin(api::ExecMatch),
    Override(f64),
}

impl ExecResult {
    /// Factory return: the caller must root this before any collecting action.
    /// The builtin result must have been requested with materialize=true.
    pub(crate) fn object(self) -> f64 {
        match self {
            Self::Builtin(result) => {
                assert!(!result.array.is_null());
                js_nanbox_pointer(result.array as i64)
            }
            Self::Override(value) => value,
        }
    }
}

pub(super) fn semantic_object(value: f64) -> bool {
    if crate::proxy::reflect_value_is_object(value) {
        return true;
    }
    // Only a non-object miss reaches the host check: a class constructor value.
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return crate::object::class_ref_id(value).is_some();
    }
    false
}
pub(crate) fn require_object(value: f64) -> Result<(), EngineError> {
    if semantic_object(value) {
        Ok(())
    } else {
        Err(EngineError::Type("RegExp operation requires an object"))
    }
}

pub(super) fn is_regexp(value: &RuntimeHandle<'_>) -> Result<bool, EngineError> {
    if !semantic_object(value.get_nanbox_f64()) {
        return Ok(false);
    }
    let marker = get_symbol(value, "match")?;
    if marker.to_bits() != crate::value::TAG_UNDEFINED {
        return Ok(crate::value::js_is_truthy(marker) != 0);
    }
    Ok(
        crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(
            (crate::value::js_nanbox_get_pointer(value.get_nanbox_f64()) as usize) as i64,
        ))
        .is_some(),
    )
}

pub(crate) fn get(owner: &RuntimeHandle<'_>, name: &[u8]) -> Result<f64, EngineError> {
    if let Some(result) = crate::object::regex_read_sites::read_named(owner, name) {
        return result;
    }
    api::caught(|| {
        let key = crate::string::canonical_key(name);
        let value = owner.get_nanbox_f64();
        crate::proxy::js_reflect_get(value, js_nanbox_string(key as i64), value)
    })
}

pub(crate) fn call_one(
    method: &RuntimeHandle<'_>,
    receiver: &RuntimeHandle<'_>,
    argument: &RuntimeHandle<'_>,
) -> Result<f64, EngineError> {
    let scope = RuntimeHandleScope::new();
    api::caught(|| {
        if crate::proxy_hooks::proxy_is_proxy(method.get_nanbox_f64()) == 1 {
            // The generic value-call bridge drops this for proxies. Supply
            // the actual receiver and an exact one-element GC argument array.
            let args = scope.root_raw_mut_ptr(crate::array::js_array_alloc(1));
            let grown = args.with_mut_ptr(|args| {
                crate::array::js_array_push_f64(args, argument.get_nanbox_f64())
            });
            args.set_raw_mut_ptr(grown);
            let args = args.with_mut_ptr::<crate::array::ArrayHeader, _>(|args| {
                js_nanbox_pointer(args as i64)
            });
            crate::proxy_hooks::proxy_apply(
                method.get_nanbox_f64(),
                receiver.get_nanbox_f64(),
                args,
            )
        } else {
            let args = [argument.get_nanbox_f64()];
            unsafe {
                crate::closure::native_call_value_this(
                    method.get_nanbox_f64(),
                    crate::closure::JsThis::from_f64(receiver.get_nanbox_f64()),
                    args.as_ptr(),
                    1,
                )
            }
        }
    })
}

/// The actual native provider owns invocation context and a caught completion.
/// The existing handles plus its exact argument roots survive callback GC.
#[cfg(feature = "native-host-objects")]
pub(super) fn call_host(
    method: &RuntimeHandle<'_>,
    receiver: &RuntimeHandle<'_>,
    arguments: &[f64],
) -> Result<f64, EngineError> {
    let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
    crate::object::host_global::invoke_function(
        method.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
        arguments,
    )
    .map_err(|thrown| {
        EngineError::Abrupt(
            crate::exception::catch_thrown(|| crate::exception::throw_program_value(thrown))
                .unwrap_err(),
        )
    })
}

#[cfg(test)]
thread_local! {
    /// `Get(R, "exec")` lookups `execute` performed on this thread.
    pub(crate) static EXEC_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// RegExpExec with operation-owned limits. Lookup happens on every iteration;
/// a callback may replace exec or recompile the receiver before the next one.
/// Only the known builtin may omit materialization for a boolean test.
/// `reuse` is consulted only on the builtin path, after the lookup or after
/// proving the lookup would reach the builtin without running anything.
pub(crate) fn execute(
    receiver: &RuntimeHandle<'_>,
    input: &RuntimeHandle<'_>,
    materialize: bool,
    budget: &mut Budget,
    memory: &MemoryBudget,
    poll: &mut impl FnMut() -> Result<(), EngineError>,
    reuse: Option<&api::Reuse<'_, '_>>,
) -> Result<Option<ExecResult>, EngineError> {
    execute_owned(
        receiver,
        input,
        materialize,
        budget,
        memory,
        poll,
        reuse,
        None,
    )
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn execute_owned(
    receiver: &RuntimeHandle<'_>,
    input: &RuntimeHandle<'_>,
    materialize: bool,
    budget: &mut Budget,
    memory: &MemoryBudget,
    poll: &mut impl FnMut() -> Result<(), EngineError>,
    reuse: Option<&api::Reuse<'_, '_>>,
    owner: Option<&RuntimeHandle<'_>>,
) -> Result<Option<ExecResult>, EngineError> {
    host::charge(budget, 1)?;
    if crate::object::regex_read_sites::exec_is_builtin(receiver.get_nanbox_f64()) {
        return builtin(
            receiver,
            input,
            materialize,
            budget,
            memory,
            poll,
            reuse,
            owner,
        );
    }
    require_object(receiver.get_nanbox_f64())?;
    input.with_mut_ptr::<StringHeader, _>(|input| crate::string::js_string_addref(input));
    let scope = RuntimeHandleScope::new();
    #[cfg(test)]
    EXEC_LOOKUPS.with(|lookups| lookups.set(lookups.get() + 1));
    let method = scope.root_nanbox_f64(get(receiver, b"exec")?);
    if let Some(result) = execute_override(&scope, &method, receiver, input)? {
        return Ok(result);
    }
    let re = crate::value::js_nanbox_get_pointer(receiver.get_nanbox_f64()) as *mut RegExpHeader;
    if !crate::regex::regexp_data_of(crate::value::js_nanbox_pointer((re) as i64)).is_some() {
        return Err(EngineError::Type(
            "RegExp builtin exec requires a RegExp receiver",
        ));
    }
    builtin(
        receiver,
        input,
        materialize,
        budget,
        memory,
        poll,
        reuse,
        owner,
    )
}

/// RegExpBuiltinExec on the validated RegExp `receiver` holds, over the
/// caller's rooted `input`.
fn builtin(
    receiver: &RuntimeHandle<'_>,
    input: &RuntimeHandle<'_>,
    materialize: bool,
    budget: &mut Budget,
    memory: &MemoryBudget,
    poll: &mut impl FnMut() -> Result<(), EngineError>,
    reuse: Option<&api::Reuse<'_, '_>>,
    owner: Option<&RuntimeHandle<'_>>,
) -> Result<Option<ExecResult>, EngineError> {
    let output = if materialize {
        api::ExecOutput::Object
    } else {
        api::ExecOutput::Test
    };
    // The method owner is threaded only by native host thunks: it classifies.
    #[cfg(feature = "native-host-objects")]
    if let Some(owner) = owner {
        let scope = RuntimeHandleScope::new();
        let constructor = scope.root_nanbox_f64(api::caught(|| {
            crate::object::global_this::host_regexp_intrinsics::owner_prototype(
                owner.get_nanbox_f64(),
                128,
            )
        })?);
        return api::execute_rooted_observed(
            receiver,
            input,
            output,
            budget,
            memory,
            poll,
            reuse,
            Some(&constructor),
        )
        .map(|result| result.map(ExecResult::Builtin));
    }
    api::execute_rooted(receiver, input, output, budget, memory, poll, reuse)
        .map(|result| result.map(ExecResult::Builtin))
}

/// The observable half of RegExpExec: call a looked-up `exec` that is not the
/// builtin, and check what it returns. `Ok(None)` means the builtin runs.
fn execute_override(
    scope: &RuntimeHandleScope,
    method: &RuntimeHandle<'_>,
    receiver: &RuntimeHandle<'_>,
    input: &RuntimeHandle<'_>,
) -> Result<Option<Option<ExecResult>>, EngineError> {
    let callable = crate::proxy_hooks::proxy_wraps_callable(method.get_nanbox_f64());
    let builtin =
        crate::object::regex_proto_thunks::is_builtin_regexp_exec(method.get_nanbox_f64());
    if callable && !builtin {
        let argument = scope.root_nanbox_f64(
            input.with_const_ptr::<StringHeader, _>(|input| js_nanbox_string(input as i64)),
        );
        let value = call_one(method, receiver, &argument)?;
        if value.to_bits() == TAG_NULL {
            return Ok(Some(None));
        }
        if !semantic_object(value) {
            return Err(EngineError::Type(
                "RegExp exec method must return an object or null",
            ));
        }
        return Ok(Some(Some(ExecResult::Override(value))));
    }
    Ok(None)
}

/// ToString is the identity for a string primitive. Heap strings need no
/// allocation; an immediate may materialize, so callers keep their other
/// managed inputs rooted. Mark the returned storage shared just as the
/// ordinary conversion does, without registering a redundant argument root.
#[inline]
pub(crate) fn primitive_string(value: f64) -> Option<*mut StringHeader> {
    let value_kind = crate::value::JSValue::from_bits(value.to_bits());
    if !value_kind.is_string() && !value_kind.is_short_string() {
        return None;
    }
    let string = crate::value::js_get_string_pointer_unified(value) as *mut StringHeader;
    crate::string::js_string_addref(string);
    Some(string)
}

pub(crate) fn to_string(value: &RuntimeHandle<'_>) -> Result<*mut StringHeader, EngineError> {
    if let Some(string) = primitive_string(value.get_nanbox_f64()) {
        return Ok(string);
    }
    let scope = RuntimeHandleScope::new();
    let primitive = if semantic_object(value.get_nanbox_f64()) {
        scope.root_nanbox_f64(to_primitive(value, true)?)
    } else {
        scope.root_nanbox_f64(value.get_nanbox_f64())
    };
    // Abstract ToString rejects Symbols, including the result of an object's
    // conversion. The String constructor's explicit Symbol display is separate.
    if unsafe { crate::symbol::js_is_symbol(primitive.get_nanbox_f64()) } != 0 {
        return Err(EngineError::Type(
            "Cannot convert a Symbol value to a string",
        ));
    }
    let string =
        api::caught(|| crate::value::js_jsvalue_to_string_coerce(primitive.get_nanbox_f64()))?;
    crate::string::js_string_addref(string);
    Ok(string)
}

pub(crate) fn get_symbol(owner: &RuntimeHandle<'_>, name: &str) -> Result<f64, EngineError> {
    if let Some(result) = crate::object::regex_read_sites::read_symbol_data(owner, name) {
        return Ok(result);
    }
    api::caught(|| {
        let key = crate::symbol::well_known_symbol(name);
        let value = owner.get_nanbox_f64();
        crate::proxy::js_reflect_get(value, js_nanbox_pointer(key as i64), value)
    })
}

pub(crate) fn set_last_index(owner: &RuntimeHandle<'_>, value: f64) -> Result<(), EngineError> {
    super::set_last_index_caught(owner.get_nanbox_f64(), value).map_err(EngineError::Abrupt)
}

/// Abstract ToNumber, including object conversion with the number hint.
/// Number(bigint) is intentionally allowed by Perry's Number constructor;
/// limits and lastIndex use this stricter abstract operation instead.
pub(crate) fn to_number(value: &RuntimeHandle<'_>) -> Result<f64, EngineError> {
    let scope = RuntimeHandleScope::new();
    let primitive = if semantic_object(value.get_nanbox_f64()) {
        scope.root_nanbox_f64(to_primitive(value, false)?)
    } else {
        scope.root_nanbox_f64(value.get_nanbox_f64())
    };
    if crate::value::JSValue::from_bits(primitive.get_nanbox_f64().to_bits()).is_bigint() {
        return Err(EngineError::Type(
            "Cannot convert a BigInt value to a number",
        ));
    }
    api::caught(|| crate::builtins::js_number_coerce(primitive.get_nanbox_f64()))
}

fn to_primitive(value: &RuntimeHandle<'_>, string_hint: bool) -> Result<f64, EngineError> {
    use super::perex_replace::callable;
    use super::perex_replace_storage::{call, List};
    let scope = RuntimeHandleScope::new();
    let method = scope.root_nanbox_f64(get_symbol(value, "toPrimitive")?);
    let mut budget = Budget::new(api::WORK);
    let memory = MemoryBudget::new(api::SCRATCH_BYTES);
    if !matches!(
        method.get_nanbox_f64().to_bits(),
        TAG_NULL | crate::value::TAG_UNDEFINED
    ) {
        if !callable(&method)? {
            return Err(EngineError::Type("Symbol.toPrimitive is not callable"));
        }
        let mut args = List::new(&scope)?;
        let name = if string_hint { b"string" } else { b"number" };
        let hint = api::caught(|| crate::string::js_string_from_bytes(name.as_ptr(), 6))?;
        args.push(js_nanbox_string(hint as i64), &mut budget)?;
        let result = call(&method, value, &args, &memory)?;
        if semantic_object(result) {
            return Err(EngineError::Type(
                "Cannot convert object to primitive value",
            ));
        }
        return Ok(result);
    }
    let args = List::new(&scope)?;
    let order = if string_hint {
        [b"toString".as_slice(), b"valueOf"]
    } else {
        [b"valueOf".as_slice(), b"toString"]
    };
    for name in order {
        let local = RuntimeHandleScope::new();
        let method = local.root_nanbox_f64(get(value, name)?);
        if callable(&method)? {
            let result = call(&method, value, &args, &memory)?;
            if !semantic_object(result) {
                return Ok(result);
            }
        }
    }
    Err(EngineError::Type(
        "Cannot convert object to primitive value",
    ))
}

pub(crate) fn to_length(value: &RuntimeHandle<'_>) -> Result<f64, EngineError> {
    let n = to_number(value)?;
    Ok(if n.is_nan() || n <= 0.0 {
        0.0
    } else {
        n.floor().min(9_007_199_254_740_991.0)
    })
}

pub(crate) fn same_value(
    a: &RuntimeHandle<'_>,
    b: &RuntimeHandle<'_>,
) -> Result<bool, EngineError> {
    let av = crate::value::JSValue::from_bits(a.get_nanbox_f64().to_bits());
    let bv = crate::value::JSValue::from_bits(b.get_nanbox_f64().to_bits());
    if av.is_any_string() && bv.is_any_string() {
        let scope = RuntimeHandleScope::new();
        let a = scope.root_string_ptr(to_string(a)?);
        let b = scope.root_string_ptr(to_string(b)?);
        return Ok(a
            .with_const_ptr(|a| b.with_const_ptr(|b| crate::string::js_string_equals(a, b)))
            != 0);
    }
    Ok(
        crate::object::js_object_is(a.get_nanbox_f64(), b.get_nanbox_f64()).to_bits()
            == crate::value::TAG_TRUE,
    )
}

/// RegExp.prototype.test's RegExpExec on a heap string. When the `exec`
/// lookup proves the builtin without running anything, RegExpBuiltinExec runs
/// on the two current addresses with no handle at all: nothing before the
/// search can collect, and the search roots what it still needs only if it
/// polls (`api::search_builtin`). Any other receiver takes the observable
/// path, rooted, exactly as `execute` runs it.
pub(crate) fn test_string(receiver: f64, input: *const StringHeader) -> Result<bool, EngineError> {
    // RegExpBuiltinExec step 2: Get(R, "lastIndex") (ECMA-262 22.2.7.2). On
    // the builtin fact the receiver is on its birth layout, whose own keys are
    // `[[RegExpMatcher]]` (slot 0) and the own writable data `lastIndex` every
    // RegExp has (slot 1, 22.2.3.1 RegExpAlloc): the Get is that slot's value.
    if let Some(re) = super::instance::builtin(receiver) {
        crate::object::regex_read_sites::count_exec_proof(true);
        // SAFETY: admitted just now; nothing collected since.
        let (data, last_index) = unsafe {
            (
                super::instance::builtin_data(re),
                super::instance::builtin_last_index(re),
            )
        };
        return test_builtin(re, data, input, last_index);
    }
    // Any other layout keeps the keyed brand read and the ordinary Get.
    let data = crate::object::regex_read_sites::observable_exec_data(receiver);
    crate::object::regex_read_sites::count_exec_proof(data.is_some());
    if let Some(data) = data {
        // The proof read the receiver's shape: it is an object pointer.
        let re = (receiver.to_bits() & crate::value::POINTER_MASK) as *mut RegExpHeader;
        return test_builtin(re, data, input, super::get_last_index(re));
    }
    let mut budget = Budget::new(api::WORK);
    let memory = MemoryBudget::new(api::SCRATCH_BYTES);
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let input = scope.root_string_ptr(input);
    execute(
        &receiver,
        &input,
        false,
        &mut budget,
        &memory,
        &mut host::poll,
        None,
    )
    .map(|result| result.is_some())
}

/// RegExpBuiltinExec for `test` once `Get(R, "exec")` is known to be the
/// builtin: no handle, the search roots what it needs only if it polls. The
/// one entry every builtin `test` takes into the search: the generic thunk
/// after its exec proof, and a method site whose ShapeIds proved it. The
/// caller reads `re`'s data and its `lastIndex` value (nothing may run
/// between that read and this call).
#[inline(always)]
pub(crate) fn test_builtin(
    re: *mut RegExpHeader,
    data: *const super::RegExpData,
    input: *const StringHeader,
    last_index: f64,
) -> Result<bool, EngineError> {
    let mut budget = Budget::new(api::WORK);
    let memory = MemoryBudget::new(api::SCRATCH_BYTES);
    let found = api::search_builtin(
        re,
        data,
        input,
        last_index,
        host::CaptureMode::Full,
        &mut budget,
        &memory,
        &mut None,
        &mut host::poll,
    )?;
    Ok(found.is_some())
}

pub(crate) fn test_value(
    _this: crate::closure::JsThis,
    receiver: f64,
    argument: f64,
) -> Result<bool, EngineError> {
    // ToString of a heap string is the identity: it cannot throw, allocate
    // or run user code. RegExpExec still validates the receiver and observes
    // exec before entering the engine. SSO and other values use the shared
    // conversion path, which roots materialized strings and rejects Symbols.
    let value = crate::value::JSValue::from_bits(argument.to_bits());
    if value.is_string() {
        return test_string(receiver, value.as_string_ptr());
    }
    // A non-string coercion can have effects: reject a primitive receiver
    // first, and keep both receiver and argument rooted while it runs.
    require_object(receiver)?;
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let argument = scope.root_nanbox_f64(argument);
    let input = scope.root_string_ptr(to_string(&argument)?);
    // Nothing collects between the coercion's result and the search entry.
    input.with_const_ptr::<StringHeader, _>(|input| test_string(receiver.get_nanbox_f64(), input))
}
