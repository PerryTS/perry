//! String match/search and their RegExp symbol methods. Original strings stay
//! rooted; only final JS output is materialized, and one budget spans a loop.
use super::perex_api as api;
use super::perex_dispatch as dispatch;
use super::perex_memory::MemoryBudget;
use super::perex_owner::HeapSubject;
use super::perex_replace_storage::List;
use super::perex_runtime::{self as host, CaptureMode, EngineError};
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::regex::perex_runtime::Limits;
use crate::string::StringHeader;
use crate::value::{TAG_NULL, TAG_UNDEFINED, js_nanbox_pointer, js_nanbox_string};
use perex::Budget;
use perex::binding::BoundSubject;
use perex::span::{BoundSpan, ReadProgress, Span};

#[derive(Clone, Copy)]
pub(crate) enum Operation {
    Match,
    Search,
}
impl Operation {
    fn symbol(self) -> &'static str {
        match self {
            Self::Match => "match",
            Self::Search => "search",
        }
    }
}

pub(crate) fn flags(receiver: f64) -> Result<*mut StringHeader, EngineError> {
    dispatch::require_object(receiver)?;
    // The eight Gets below would each reach a builtin flag getter over this
    // RegExp's header, which `perex_construct` publishes together with the
    // canonical flags text in spec order (`dgimsuvy`, `FLAG_TEXT_ORDER`). So the
    // answer is that text. Each Get went through `js_reflect_get` in a trap
    // frame: ~70k instructions for a two-flag RegExp (#10518).
    let re = crate::value::js_nanbox_get_pointer(receiver) as *const super::RegExpHeader;
    if crate::regex::regexp_data_of(crate::value::js_nanbox_pointer((re) as i64)).is_some()
        && crate::object::regex_read_sites::flag_getters(receiver)
    {
        let text = unsafe { (*crate::regex::regexp_data_ptr(re)).flags_ptr } as *mut StringHeader;
        if !text.is_null() {
            return Ok(text);
        }
    }
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    // Node's Get order (`sticky` before `unicodeSets`, observable through
    // user getters); the text keeps the canonical `d g i m s u v y` order.
    let mut present = [false; 8];
    for (name, slot) in FLAG_READ_ORDER {
        present[slot] = crate::value::js_is_truthy(dispatch::get(&receiver, name)?) != 0;
    }
    let mut output = [0u8; 8];
    let mut length = 0;
    for (slot, byte) in FLAG_TEXT_ORDER.iter().enumerate() {
        if present[slot] {
            output[length] = *byte;
            length += 1;
        }
    }
    api::caught(|| crate::string::js_string_from_bytes(output.as_ptr(), length as u32))
}

/// The flag characters of `RegExp.prototype.flags` in their text order.
const FLAG_TEXT_ORDER: [u8; 8] = *b"dgimsuvy";

/// The flag properties in node's `Get` order with their index in
/// [`FLAG_TEXT_ORDER`]: V8 reads `sticky` before `unicodeSets`.
const FLAG_READ_ORDER: [(&[u8], usize); 8] = [
    (b"hasIndices", 0),
    (b"global", 1),
    (b"ignoreCase", 2),
    (b"multiline", 3),
    (b"dotAll", 4),
    (b"unicode", 5),
    (b"sticky", 7),
    (b"unicodeSets", 6),
];

pub(super) fn subject(
    input: RuntimeHandle<'_>,
) -> Result<BoundSubject<HeapSubject<'_>>, EngineError> {
    api::bind_heap_subject(input)
}

/// `(global, unicode)` for an operation that needs only those two bits.
///
/// The spec reads `rx.flags` here. On a pristine RegExp that Get runs no user
/// code — the builtin getter derives its string from the very header bits this
/// reads — so it is skippable by the argument the direct replace path already
/// makes about `exec`. Doing it generically cost about 36% of a short
/// `String.prototype.replace`: `js_reflect_get`, an accessor-descriptor lookup,
/// a shape lookup, a setjmp trap frame, a freshly allocated flags string and a
/// `from_utf8` scan of it, to recover two booleans (#10518).
///
/// `js_regexp_new` stores `unicode` as `contains('u') || contains('v')`, which
/// is exactly what `scan_flags` derives, so the two agree by construction.
#[inline]
pub(super) fn match_flags(
    receiver: &RuntimeHandle<'_>,
    budget: &mut Budget,
) -> Result<(bool, bool), EngineError> {
    let value = receiver.get_nanbox_f64();
    if let Some(re) = crate::object::regex_read_sites::flag_receiver(value) {
        // The flag accessors are the builtins over this receiver's internal
        // flags: neither collects nor calls user code.
        let data = unsafe { &*crate::regex::instance::builtin_data(re) };
        return Ok((data.global, data.unicode));
    }
    let scope = RuntimeHandleScope::new();
    let flags = scope.root_nanbox_f64(dispatch::get(receiver, b"flags")?);
    let flags = scope.root_string_ptr(dispatch::to_string(&flags)?);
    scan_flags(&flags, budget)
}

pub(super) fn scan_flags(
    flags: &RuntimeHandle<'_>,
    budget: &mut Budget,
) -> Result<(bool, bool), EngineError> {
    let mut offset = 0;
    let (mut global, mut unicode) = (false, false);
    loop {
        let (end, done) = unsafe {
            flags.with_string_bytes(|bytes| {
                let end = (offset + api::QUANTUM).min(bytes.len());
                for byte in &bytes[offset..end] {
                    global |= *byte == b'g';
                    unicode |= *byte == b'u' || *byte == b'v';
                }
                (end, end == bytes.len())
            })
        };
        host::charge(budget, end - offset)?;
        if done {
            return Ok((global, unicode));
        }
        offset = end;
        host::poll()?;
    }
}

pub(super) fn advance(
    subject: &BoundSubject<HeapSubject<'_>>,
    index: f64,
    length: usize,
    unicode: bool,
    budget: &mut Budget,
) -> Result<f64, EngineError> {
    if !unicode || index + 1.0 >= length as f64 {
        return Ok(index + 1.0);
    }
    let start = index as usize;
    let mut reader = BoundSpan::new(
        subject,
        Span::new(start, start + 2).ok_or(EngineError::InvalidSpan)?,
    )
    .map_err(|e| super::perex_strings::read_error(e, |never| match never {}))?;
    let mut first = None;
    let mut pair = false;
    loop {
        let progress = reader
            .try_fold(api::QUANTUM, budget, |unit| {
                if let Some(high) = first {
                    pair = (0xd800..=0xdbff).contains(&high) && (0xdc00..=0xdfff).contains(&unit);
                } else {
                    first = Some(unit);
                }
                Ok::<(), EngineError>(())
            })
            .map_err(|e| super::perex_strings::read_error(e, |e| e))?;
        if progress == ReadProgress::Complete {
            return Ok(index + if pair { 2.0 } else { 1.0 });
        }
        host::poll()?;
    }
}

pub(crate) fn regexp(
    operation: Operation,
    receiver: f64,
    argument: f64,
) -> Result<f64, EngineError> {
    regexp_owned(operation, receiver, argument, None)
}
pub(crate) fn regexp_owned(
    operation: Operation,
    receiver: f64,
    argument: f64,
    owner: Option<f64>,
) -> Result<f64, EngineError> {
    dispatch::require_object(receiver)?;
    let scope = RuntimeHandleScope::new();
    let owner = owner.map(|v| scope.root_nanbox_f64(v));
    let receiver = scope.root_nanbox_f64(receiver);
    let argument = scope.root_nanbox_f64(argument);
    let input = scope.root_string_ptr(dispatch::to_string(&argument)?);
    regexp_string_owned(operation, &receiver, &input, owner.as_ref())
}
fn regexp_string_owned(
    operation: Operation,
    receiver: &RuntimeHandle<'_>,
    input: &RuntimeHandle<'_>,
    owner: Option<&RuntimeHandle<'_>>,
) -> Result<f64, EngineError> {
    let memory = MemoryBudget::new(api::SCRATCH_BYTES);
    let mut budget = Budget::new(api::WORK);
    match operation {
        Operation::Search => search(receiver, input, &mut budget, &memory, owner),
        Operation::Match => matches(receiver, input, &mut budget, &memory, owner),
    }
}

fn search(
    receiver: &RuntimeHandle<'_>,
    input: &RuntimeHandle<'_>,
    budget: &mut Budget,
    memory: &MemoryBudget,
    owner: Option<&RuntimeHandle<'_>>,
) -> Result<f64, EngineError> {
    let scope = RuntimeHandleScope::new();
    let previous = scope.root_nanbox_f64(dispatch::get(receiver, b"lastIndex")?);
    if previous.get_nanbox_f64().to_bits() != 0 {
        dispatch::set_last_index(receiver, 0.0)?;
    }
    let result = dispatch::execute_owned(
        receiver,
        input,
        true,
        Limits { budget, memory },
        &mut host::poll,
        None,
        owner,
    )?;
    let result = scope.root_nanbox_f64(result.map_or(f64::from_bits(TAG_NULL), |r| r.object()));
    let current = scope.root_nanbox_f64(dispatch::get(receiver, b"lastIndex")?);
    if !dispatch::same_value(&current, &previous)? {
        dispatch::set_last_index(receiver, previous.get_nanbox_f64())?;
    }
    if result.get_nanbox_f64().to_bits() == TAG_NULL {
        Ok(-1.0)
    } else {
        dispatch::get(&result, b"index")
    }
}

fn matches(
    receiver: &RuntimeHandle<'_>,
    input: &RuntimeHandle<'_>,
    budget: &mut Budget,
    memory: &MemoryBudget,
    owner: Option<&RuntimeHandle<'_>>,
) -> Result<f64, EngineError> {
    let (global, unicode) = match_flags(receiver, budget)?;
    if !global {
        return dispatch::execute_owned(
            receiver,
            input,
            true,
            Limits { budget, memory },
            &mut host::poll,
            None,
            owner,
        )
        .map(|result| result.map_or(f64::from_bits(TAG_NULL), |r| r.object()));
    }
    dispatch::set_last_index(receiver, 0.0)?;
    let scope = RuntimeHandleScope::new();
    let subject = subject(input.dup())?;
    let reuse = api::Reuse::new(&scope, receiver, input.dup(), &subject, budget);
    let length = input.with_const_ptr::<StringHeader, _>(|s| unsafe { (*s).utf16_len as usize });
    // An `owner` also records the legacy statics of each match.
    if owner.is_none() && super::perex_replace_direct::admissible(receiver, &reuse) {
        return direct_matches(
            &scope,
            &subject,
            &reuse,
            length,
            unicode,
            Limits { budget, memory },
        );
    }
    let array = scope.root_raw_mut_ptr(api::caught(|| crate::array::js_array_alloc(0))?);
    let mut count = 0u32;
    loop {
        // A fresh scope per iteration bounds roots regardless of match count.
        let iteration = RuntimeHandleScope::new();
        let result = dispatch::execute_owned(
            receiver,
            input,
            false,
            Limits { budget, memory },
            &mut host::poll,
            Some(&reuse),
            owner,
        )?;
        let Some(result) = result else {
            return Ok(if count == 0 {
                f64::from_bits(TAG_NULL)
            } else {
                array.with_mut_ptr::<crate::array::ArrayHeader, _>(|array| {
                    js_nanbox_pointer(array as i64)
                })
            });
        };
        let string = match result {
            dispatch::ExecResult::Builtin(found) => api::caught(|| {
                super::perex_strings::copy_span_near(
                    &subject,
                    found.full,
                    // `reuse` binds this same `subject`.
                    reuse.near(),
                    budget,
                    api::OUTPUT_BYTES,
                    api::QUANTUM,
                    &mut host::poll,
                )
            })??,
            dispatch::ExecResult::Override(value) => {
                let result = iteration.root_nanbox_f64(value);
                let value = iteration.root_nanbox_f64(dispatch::get(&result, b"0")?);
                dispatch::to_string(&value)?
            }
        };
        let string = iteration.root_string_ptr(string);
        count = count.checked_add(1).ok_or(EngineError::Storage(
            super::perex_memory::StorageError::Limit,
        ))?;
        let grown = api::caught(|| {
            // Push roots the array and the value before it grows.
            let value = string.with_const_ptr::<StringHeader, _>(|s| js_nanbox_string(s as i64));
            array.with_mut_ptr(|array| crate::array::js_array_push_f64(array, value))
        })?;
        array.set_raw_mut_ptr(grown);
        if string.with_const_ptr::<StringHeader, _>(|s| unsafe { (*s).utf16_len == 0 }) {
            let index = iteration.root_nanbox_f64(dispatch::get(receiver, b"lastIndex")?);
            let index = dispatch::to_length(&index)?;
            let next = advance(&subject, index, length, unicode, budget)?;
            dispatch::set_last_index(receiver, next)?;
        }
        host::poll()?;
    }
}

/// The matches of a global RegExp whose every step is the builtin one: no code
/// runs between two searches, so nothing can see the `lastIndex` each would
/// leave. The caller stored 0, which is also what the last, failing one leaves
/// (see `perex_replace_direct`).
fn direct_matches(
    scope: &RuntimeHandleScope,
    subject: &BoundSubject<HeapSubject<'_>>,
    reuse: &api::Reuse<'_, '_>,
    length: usize,
    unicode: bool,
    Limits { budget, memory }: Limits<'_, '_>,
) -> Result<f64, EngineError> {
    #[cfg(test)]
    super::perex_replace_direct::note_direct_match();
    let mut found = None;
    let mut copies = super::perex_strings::SpanCopies::new(subject)?;
    let mut slots = None;
    let mut start = 0;
    while start <= length {
        host::charge(budget, 1)?;
        let Some(full) = reuse.find(start, CaptureMode::Full, budget, memory, &mut slots)? else {
            break;
        };
        start = if full.is_empty() {
            advance(subject, full.end() as f64, length, unicode, budget)? as usize
        } else {
            full.end()
        };
        let text = copies.copy(full.start(), full.end(), budget)?;
        let text = crate::value::js_nanbox_string(text as i64);
        if found.is_none() {
            let text = scope.root_nanbox_f64(text);
            let mut list = List::new(scope)?;
            list.push(text.get_nanbox_f64(), budget)?;
            found = Some(list);
        } else if let Some(list) = &mut found {
            list.push_unseen(text, budget)?;
        }
    }
    Ok(found.map_or(f64::from_bits(TAG_NULL), |list| list.value()))
}

pub(crate) fn string(
    operation: Operation,
    receiver: f64,
    pattern: f64,
) -> Result<f64, EngineError> {
    let r = crate::value::JSValue::from_bits(receiver.to_bits());
    if r.is_null() || r.is_undefined() {
        return Err(EngineError::Type(
            "String method called on null or undefined",
        ));
    }
    if crate::object::regex_read_sites::builtin_behavior(pattern) {
        // `Get(pattern, @@match)` would reach the builtin without running
        // code; through the generic property path it was ~8% of a short
        // `match` (#10518). Call what it would have returned.
        return regexp(operation, pattern, receiver);
    }
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let pattern = scope.root_nanbox_f64(pattern);
    if dispatch::semantic_object(pattern.get_nanbox_f64()) {
        let method = scope.root_nanbox_f64(dispatch::get_symbol(&pattern, operation.symbol())?);
        if !matches!(method.get_nanbox_f64().to_bits(), TAG_UNDEFINED | TAG_NULL) {
            if !crate::proxy_hooks::proxy_wraps_callable(method.get_nanbox_f64()) {
                return Err(EngineError::Type("RegExp symbol method is not callable"));
            }
            return dispatch::call_one(&method, &pattern, &receiver);
        }
    }
    let input = scope.root_string_ptr(dispatch::to_string(&receiver)?);
    // RegExpCreate initializes a new intrinsic RegExp. It does not perform
    // the RegExp constructor's IsRegExp/constructor-identity shortcuts.
    let source = if pattern.get_nanbox_f64().to_bits() == TAG_UNDEFINED {
        api::caught(|| crate::string::js_string_from_bytes(b"".as_ptr(), 0))?
    } else {
        dispatch::to_string(&pattern)?
    };
    let source = scope.root_string_ptr(source);
    let flags = scope.root_string_ptr(api::caught(|| {
        crate::string::js_string_from_bytes(b"".as_ptr(), 0)
    })?);
    let re = api::caught(|| {
        source.with_const_ptr(|source| {
            flags.with_const_ptr(|flags| super::perex_construct::new(source, flags))
        })
    })??;
    let re = scope.root_nanbox_f64(js_nanbox_pointer(re as i64));
    let method = scope.root_nanbox_f64(dispatch::get_symbol(&re, operation.symbol())?);
    if !crate::proxy_hooks::proxy_wraps_callable(method.get_nanbox_f64()) {
        return Err(EngineError::Type("RegExp symbol method is not callable"));
    }
    let argument = scope.root_nanbox_f64(
        input.with_const_ptr::<StringHeader, _>(|input| js_nanbox_string(input as i64)),
    );
    dispatch::call_one(&method, &re, &argument)
}

pub(crate) extern "C" fn match_thunk(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    api::finish(regexp(Operation::Match, this.as_f64(), arg))
}
pub(crate) extern "C" fn search_thunk(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    api::finish(regexp(Operation::Search, this.as_f64(), arg))
}
