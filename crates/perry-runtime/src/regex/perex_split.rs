//! String.split and generic RegExp @@split using original UTF-16 spans.
//! Species/exec hooks retain ordinary traced values; no input conversion buffer.
use super::perex_api as api;
use super::perex_dispatch as dispatch;
use super::perex_match_search::subject;
use super::perex_memory::MemoryBudget;
use super::perex_output::Output;
use super::perex_owner::GcProgram;
use super::perex_owner::HeapSubject;
use super::perex_replace::{callable, index_property};
use super::perex_replace_storage::{List, Units, boxed, call_values, length, text};
use super::perex_runtime::{self as host, CaptureMode, EngineError};
use super::perex_strings::SpanCopies;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::regex::perex_runtime::Limits;
use crate::regex::perex_runtime::SearchLimits;
use crate::value::{TAG_NULL, TAG_UNDEFINED, js_nanbox_pointer};
use perex::Budget;
use perex::binding::{BoundProgram, BoundSubject, SubjectError};
use perex::input::Position;

/// Literal String operations also accept Perry's raw Buffer/FFI payloads.
/// An encoding error selects byte coordinates for that host operation only;
/// resource failures still propagate and regex input validation stays strict.
fn literal_subject(
    input: RuntimeHandle<'_>,
) -> Result<Option<BoundSubject<HeapSubject<'_>>>, EngineError> {
    match subject(input) {
        Ok(bound) => Ok(Some(bound)),
        Err(EngineError::Subject(SubjectError::Encoding(_))) => Ok(None),
        Err(error) => Err(error),
    }
}

fn limit(value: &RuntimeHandle<'_>) -> Result<usize, EngineError> {
    if value.get_nanbox_f64().to_bits() == TAG_UNDEFINED {
        return Ok(u32::MAX as usize);
    }
    let n = dispatch::to_number(value)?;
    Ok(if !n.is_finite() || n == 0.0 {
        0
    } else {
        n.trunc().rem_euclid(4_294_967_296.0) as usize
    })
}

fn advance(
    units: &mut Units<'_, '_>,
    index: usize,
    size: usize,
    unicode: bool,
    budget: &mut Budget,
) -> Result<usize, EngineError> {
    if unicode
        && index + 1 < size
        && (0xd800..=0xdbff).contains(&units.at(index, budget)?)
        && (0xdc00..=0xdfff).contains(&units.at(index + 1, budget)?)
    {
        return Ok(index + 2);
    }
    Ok(index + 1)
}

// Counts forward splits taken, and the work the last one charged, so tests can
// tell which path ran and how its cost scales.
#[cfg(test)]
thread_local! {
    pub(crate) static FORWARD_SPLITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(crate) static LAST_FORWARD_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The program for split's forward search, when it is admissible (#10165).
///
/// The specification tries a sticky match at every position `q`. A non-sticky
/// search from `q` returns the leftmost position `s >= q` where the pattern
/// matches, with the same match a sticky attempt at `s` finds, so the attempts
/// at `q..s` can be skipped without changing any piece or capture, and empty
/// matches and Unicode advancement line up. The skipped attempts are
/// unobservable only when nothing can see a RegExpExec happen:
/// - the splitter came from the intrinsic `RegExp` (absent or intrinsic
///   species), so it is a fresh object no user code holds, and its skipped
///   `lastIndex` writes cannot be seen;
/// - its `exec` resolves, without running a getter, to the builtin data
///   property, so the skipped `Get(exec)` calls cannot be seen either.
///
/// The program is compiled from the splitter's own internal source and flags
/// without `y`. Anything else keeps the per-position sticky loop.
fn forward_program<'s>(
    scope: &'s RuntimeHandleScope,
    constructor: Option<&RuntimeHandle<'_>>,
    splitter: &RuntimeHandle<'_>,
    budget: &mut Budget,
) -> Option<BoundProgram<GcProgram<'s>>> {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return None;
    }
    if constructor.is_some_and(|c| {
        !crate::object::regex_proto_thunks::is_intrinsic_regexp_constructor(c.get_nanbox_f64())
    }) {
        return None;
    }
    let value = splitter.get_nanbox_f64();
    let re = crate::value::js_nanbox_get_pointer(value) as *const super::RegExpHeader;
    if !crate::object::regex_read_sites::exec_is_builtin(value) {
        return None;
    }
    let splitter = scope.root_raw_const_ptr(re);
    let program = super::perex_construct::nonsticky_program(scope, &splitter).ok()?;
    api::bind_program(program, budget).ok()
}

/// Split's forward search over `bound`, from the start (#10165). The caller
/// has established that nothing can observe the skipped sticky attempts.
fn forward_split(
    scope: &RuntimeHandleScope,
    input: &RuntimeHandle<'_>,
    bound: &BoundSubject<HeapSubject<'_>>,
    forward: &BoundProgram<GcProgram<'_>>,
    lim: usize,
    unicode: bool,
    Limits { budget, memory }: Limits<'_, '_>,
) -> Result<f64, EngineError> {
    let mut output = List::new(scope)?;
    let mut units = Units::new(bound)?;
    let mut copies = SpanCopies::new(bound)?;
    let size = length(input);
    let (mut p, mut q) = (0, 0);
    #[cfg(test)]
    FORWARD_SPLITS.with(|n| n.set(n.get() + 1));
    let charged = |budget: &Budget| {
        #[cfg(test)]
        LAST_FORWARD_WORK.with(|w| w.set(api::WORK - budget.remaining()));
        let _ = budget;
    };
    // Each search starts where the previous one stood, so on non-ASCII
    // storage it does not seek from an end of the subject (#10164).
    let mut near: Option<Position> = None;
    // A piece is usually a few units; the loop polls once per POLL_UNITS of
    // them rather than once per piece.
    let mut stride = host::PieceStride::new();
    // Without capture groups a piece needs only the match itself; asking for
    // every capture built, filled and copied a slot array per piece to learn
    // that there were none.
    let mode = if forward
        .with_view(|program| program.capture_count())
        .map_err(EngineError::Program)?
        > 1
    {
        CaptureMode::All
    } else {
        CaptureMode::Full
    };
    while q < size {
        let (found, position) = host::find_near(
            forward,
            bound,
            q,
            near,
            mode,
            SearchLimits {
                budget,
                memory,
                quantum: api::QUANTUM,
            },
            &mut host::poll,
        )?;
        // The automaton answers without a position; keep the last one.
        near = position.or(near);
        let Some(found) = found else {
            break;
        };
        let start = found.full.start();
        // The sticky loop never tries the end of the input.
        if start >= size {
            break;
        }
        let end = found.full.end().min(size);
        if end == p {
            // Only an empty match at `p` itself: step past it, as the
            // sticky loop does.
            q = advance(&mut units, start, size, unicode, budget)?;
            stride.tick(0)?;
            continue;
        }
        push_span(&mut output, &mut copies, p, start, budget)?;
        if output.len() == lim {
            charged(budget);
            return Ok(output.value());
        }
        p = end;
        if let Some(captures) = &found.captures {
            // These private builtin exec results are unobservable. Copy only
            // the captures the split returns, directly into its rooted list.
            // Captures in lookarounds may precede or follow the full match.
            for capture in captures.iter().skip(1) {
                if let Some(span) = capture {
                    push_span(&mut output, &mut copies, span.start(), span.end(), budget)?;
                } else {
                    output.push_unseen(f64::from_bits(TAG_UNDEFINED), budget)?;
                }
                if output.len() == lim {
                    charged(budget);
                    return Ok(output.value());
                }
            }
        }
        stride.tick(p - q)?;
        q = p;
    }
    push_span(&mut output, &mut copies, p, size, budget)?;
    charged(budget);
    Ok(output.value())
}

fn push_span(
    output: &mut List<'_>,
    copies: &mut SpanCopies<'_, '_>,
    start: usize,
    end: usize,
    budget: &mut Budget,
) -> Result<(), EngineError> {
    let result = copies.copy_value(start, end, budget)?;
    output.push_unseen(result, budget)
}

/// Split by an untouched RegExp without its protocol Gets (#10518).
///
/// When `regex_read_sites::split` holds, SpeciesConstructor reaches the
/// intrinsic `RegExp` through builtin data and a builtin `@@species` accessor,
/// `Get(rx, "flags")` reaches the builtin getter over builtin flag accessors,
/// and constructing the splitter from them runs no code either. The splitter
/// is then a fresh object nothing can see, so the forward search applies, and
/// its program is the receiver's own source and flags without `y`. Through the
/// generic property path those Gets were ~60% of a short split.
///
/// `None` defers to the general algorithm, which reaches the same result: an
/// empty subject, or a `limit` whose ToUint32 could run code after the
/// skipped steps and so invalidate the proof they rest on.
fn canonical_split(
    scope: &RuntimeHandleScope,
    receiver: &RuntimeHandle<'_>,
    input: &RuntimeHandle<'_>,
    limit_value: &RuntimeHandle<'_>,
) -> Result<Option<f64>, EngineError> {
    if !limit_is_plain(limit_value)
        || !crate::object::regex_read_sites::split(receiver.get_nanbox_f64())
    {
        return Ok(None);
    }
    let lim = limit(limit_value)?;
    if lim == 0 {
        return Ok(Some(List::new(scope)?.value()));
    }
    if length(input) == 0 {
        return Ok(None);
    }
    let mut budget = Budget::new(api::WORK);
    let memory = MemoryBudget::new(api::SCRATCH_BYTES);
    let re = scope.root_raw_mut_ptr(
        crate::value::js_nanbox_get_pointer(receiver.get_nanbox_f64()) as *mut super::RegExpHeader,
    );
    let (unicode, sticky) = re.with_const_ptr::<super::RegExpHeader, _>(|re| unsafe {
        let data = &*crate::regex::regexp_data_ptr(re);
        (data.unicode, data.sticky)
    });
    // Without `y` the splitter's program is the receiver's own, which binds in
    // constant work once validated (#10166); with it, compile one without.
    let forward = if sticky {
        super::perex_construct::nonsticky_program(scope, &re)
            .and_then(|program| api::bind_program(program, &mut budget))
    } else {
        api::program(scope, &re, &mut budget, &memory, &mut host::poll)
    };
    let Ok(forward) = forward else {
        return Ok(None);
    };
    let bound = subject(input.dup())?;
    forward_split(
        scope,
        input,
        &bound,
        &forward,
        lim,
        unicode,
        Limits {
            budget: &mut budget,
            memory: &memory,
        },
    )
    .map(Some)
}

pub(crate) fn regexp(receiver: f64, argument: f64, limit_value: f64) -> Result<f64, EngineError> {
    regexp_owned(receiver, argument, limit_value, None)
}
pub(crate) fn regexp_owned(
    receiver: f64,
    argument: f64,
    limit_value: f64,
    owner: Option<f64>,
) -> Result<f64, EngineError> {
    dispatch::require_object(receiver)?;
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let owner = owner.map(|owner| scope.root_nanbox_f64(owner));
    let argument = scope.root_nanbox_f64(argument);
    let limit_value = scope.root_nanbox_f64(limit_value);
    let input = text(&scope, &argument)?;
    if let Some(result) = canonical_split(&scope, &receiver, &input, &limit_value)? {
        return Ok(result);
    }
    let constructor = super::match_all::species_owned(&receiver, owner.as_ref())?
        .map(|v| scope.root_nanbox_f64(v));
    let flags = scope.root_nanbox_f64(dispatch::get(&receiver, b"flags")?);
    let flags = text(&scope, &flags)?;
    let mut budget = Budget::new(api::WORK);
    let memory = MemoryBudget::new(api::SCRATCH_BYTES);
    let mut unicode = false;
    let mut sticky = false;
    {
        let bound = subject(flags.dup())?;
        let mut units = Units::new(&bound)?;
        for index in 0..length(&flags) {
            match units.at(index, &mut budget)? {
                117 | 118 => unicode = true,
                121 => sticky = true,
                _ => (),
            }
        }
    }
    let new_flags = if sticky {
        boxed(&flags)
    } else {
        let mut output = Output::with_capacity(length(&flags) + 1)?;
        output.string(&flags, &mut budget)?;
        output.ascii(b"y")?;
        output.finish()?
    };
    let new_flags = scope.root_nanbox_f64(new_flags);
    let splitter = scope.root_nanbox_f64(api::caught(|| match &constructor {
        None => js_nanbox_pointer(super::js_regexp_construct(
            receiver.get_nanbox_f64(),
            new_flags.get_nanbox_f64(),
        ) as i64),
        Some(constructor) => crate::object::construct_two_rooted(
            constructor.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
            new_flags.get_nanbox_f64(),
        ),
    })?);
    let mut output = List::new(&scope)?;
    let lim = limit(&limit_value)?;
    if lim == 0 {
        return Ok(output.value());
    }
    let size = length(&input);
    if size == 0 {
        if dispatch::execute_owned(
            &splitter,
            &input,
            true,
            Limits {
                budget: &mut budget,
                memory: &memory,
            },
            &mut host::poll,
            None,
            owner.as_ref(),
        )?
        .is_none()
        {
            output.push(boxed(&input), &mut budget)?;
        }
        return Ok(output.value());
    }
    let bound = subject(input.dup())?;
    let reuse = api::Reuse::new(&scope, &splitter, input.dup(), &bound, &mut budget);
    if let Some(forward) = forward_program(&scope, constructor.as_ref(), &splitter, &mut budget) {
        return forward_split(
            &scope,
            &input,
            &bound,
            &forward,
            lim,
            unicode,
            Limits {
                budget: &mut budget,
                memory: &memory,
            },
        );
    }
    let mut units = Units::new(&bound)?;
    let mut copies = SpanCopies::new(&bound)?;
    let (mut p, mut q) = (0, 0);
    while q < size {
        let local = RuntimeHandleScope::new();
        dispatch::set_last_index(&splitter, q as f64)?;
        let found = dispatch::execute_owned(
            &splitter,
            &input,
            true,
            Limits {
                budget: &mut budget,
                memory: &memory,
            },
            &mut host::poll,
            Some(&reuse),
            owner.as_ref(),
        )?;
        if let Some(found) = found {
            let found = local.root_nanbox_f64(found.object());
            let end = local.root_nanbox_f64(dispatch::get(&splitter, b"lastIndex")?);
            let end = dispatch::to_length(&end)?.min(size as f64) as usize;
            if end != p {
                push_span(&mut output, &mut copies, p, q, &mut budget)?;
                if output.len() == lim {
                    return Ok(output.value());
                }
                p = end;
                let count = local.root_nanbox_f64(dispatch::get(&found, b"length")?);
                let count = dispatch::to_length(&count)?;
                let mut capture = 1usize;
                while (capture as f64) < count {
                    // Captures are arbitrary JS values. No Get(0), index,
                    // groups or ToString(capture) occurs in this operation.
                    let value = index_property(&found, capture)?;
                    output.push(value, &mut budget)?;
                    if output.len() == lim {
                        return Ok(output.value());
                    }
                    capture += 1;
                }
                q = p;
            } else {
                q = advance(&mut units, q, size, unicode, &mut budget)?;
            }
        } else {
            q = advance(&mut units, q, size, unicode, &mut budget)?;
        }
        host::poll()?;
    }
    push_span(&mut output, &mut copies, p, size, &mut budget)?;
    Ok(output.value())
}

/// Is this `limit` free of a coercion that can run user code or throw?
///
/// The plain algorithm raises by throwing where this module returns `Err`, so
/// any input whose coercion can fail is left to the engine path rather than
/// having its exception translated.
fn limit_is_plain(limit_value: &RuntimeHandle<'_>) -> bool {
    let bits = limit_value.get_nanbox_f64().to_bits();
    bits == TAG_UNDEFINED || crate::value::JSValue::from_bits(bits).is_number()
}

/// Is this separator already a string with no lone surrogate in it?
///
/// The plain algorithm scans WTF-8 bytes where the engine reads UTF-16 units,
/// so it cannot match a separator that is one half of a valid pair --
/// `"\u{1F600}\u{1F600}".split(lowHalf)` is three parts to the engine and one
/// to a byte scan. WTF-8 spells a surrogate `ED A0..BF xx`, so this test is
/// exact rather than conservative. A separator that is not already a string is
/// excluded too: its `ToString` can run user code, and a Symbol must throw.
fn separator_is_plain(
    scope: &RuntimeHandleScope,
    separator: &RuntimeHandle<'_>,
) -> Result<bool, EngineError> {
    let jv = crate::value::JSValue::from_bits(separator.get_nanbox_f64().to_bits());
    if !jv.is_string() && !jv.is_short_string() {
        return Ok(false);
    }
    // Already a string, so this coercion runs no user code; it only puts the
    // value in the one representation whose bytes can be read.
    let sep = text(scope, separator)?;
    // SAFETY: a rooted string handle; the borrow spans no allocation or call.
    Ok(unsafe {
        sep.with_string_bytes(|bytes| {
            !bytes
                .windows(2)
                .any(|w| w[0] == 0xED && (0xA0..=0xBF).contains(&w[1]))
        })
    })
}

pub(crate) fn string(receiver: f64, separator: f64, limit_value: f64) -> Result<f64, EngineError> {
    // A string separator on a string receiver has no `@@split` and no
    // coercion that can run user code or throw: answer it before any of the
    // setup below, which is most of the cost of a short split (#10519).
    if let Some(parts) = crate::string::split_string_by_string(receiver, separator, limit_value) {
        return Ok(parts);
    }
    if matches!(receiver.to_bits(), TAG_NULL | TAG_UNDEFINED) {
        return Err(EngineError::Type(
            "String.split requires a non-null receiver",
        ));
    }
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let separator = scope.root_nanbox_f64(separator);
    let limit_value = scope.root_nanbox_f64(limit_value);
    let memory = MemoryBudget::new(api::SCRATCH_BYTES);
    if crate::object::regex_read_sites::builtin_behavior(separator.get_nanbox_f64()) {
        // `Get(separator, @@split)` would reach the builtin without running
        // code (#10518). Call what it would have returned.
        return regexp(
            separator.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
            limit_value.get_nanbox_f64(),
        );
    }
    if dispatch::semantic_object(separator.get_nanbox_f64()) {
        let method = scope.root_nanbox_f64(dispatch::get_symbol(&separator, "split")?);
        if !matches!(method.get_nanbox_f64().to_bits(), TAG_NULL | TAG_UNDEFINED) {
            if !callable(&method)? {
                return Err(EngineError::Type("Symbol.split is not callable"));
            }
            let args = [receiver.get_nanbox_f64(), limit_value.get_nanbox_f64()];
            return call_values(&method, &separator, &args, &memory);
        }
    }
    // No `@@split`, so the plain string algorithm applies and the engine has
    // nothing to contribute. Hand it to the implementation a build without the
    // engine uses.
    //
    // Linking `regex-engine` replaces `String.prototype.split` with this module
    // wholesale, so a program using a regex *anywhere* ran every split through
    // the engine's per-unit subject reader: 35,826 instructions for
    // `"alpha beta gamma delta eps0".split(" ")` against 3,662 without the
    // engine, and 2,729 in Node 26.5.1. Both arms auto-optimized, so that is the
    // implementation swap rather than the build mode.
    //
    // The plain algorithm agrees with Node on 27 cases where a byte scan and a
    // UTF-16 unit scan can disagree -- empty separator, separator longer than
    // the subject, every `limit` form, lone surrogates, an astral pair split by
    // units, a separator that is a prefix of itself at the tail -- and on every
    // non-string separator form. The one thing it does not implement is
    // `@@split`, which is why this sits below that check.
    // The two implementations report failure differently: this one returns
    // `Err(EngineError)` for `api::finish` to raise at the ABI boundary, while
    // the plain algorithm throws directly (its own boundary is the ABI). A
    // coercion that throws -- `ToNumber` on a BigInt `limit`, say -- would
    // otherwise escape as an uncaught exception, so the throw is captured here
    // and re-raised by `finish` like any other engine error.
    if limit_is_plain(&limit_value) && separator_is_plain(&scope, &separator)? {
        // The plain algorithm reports failure by throwing, where this one
        // returns `Err` for `api::finish` to raise; `delegable` has already
        // excluded every input whose coercion can throw, so nothing escapes.
        return api::caught(|| {
            crate::string::js_string_split_plain(
                receiver.get_nanbox_f64(),
                separator.get_nanbox_f64(),
                limit_value.get_nanbox_f64(),
            )
        });
    }
    string_via_engine(
        receiver.get_nanbox_f64(),
        separator.get_nanbox_f64(),
        limit_value.get_nanbox_f64(),
    )
}

/// The engine's split, for inputs `delegable` excludes.
fn string_via_engine(receiver: f64, separator: f64, limit_value: f64) -> Result<f64, EngineError> {
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let separator = scope.root_nanbox_f64(separator);
    let limit_value = scope.root_nanbox_f64(limit_value);
    let mut budget = Budget::new(api::WORK);
    let memory = MemoryBudget::new(api::SCRATCH_BYTES);
    let input = text(&scope, &receiver)?;
    let lim = limit(&limit_value)?;
    let needle = text(&scope, &separator)?;
    let mut output = List::new(&scope)?;
    if lim == 0 {
        return Ok(output.value());
    }
    if separator.get_nanbox_f64().to_bits() == TAG_UNDEFINED {
        output.push(boxed(&input), &mut budget)?;
        return Ok(output.value());
    }
    let bound = literal_subject(input.dup())?;
    let pattern = literal_subject(needle.dup())?;
    let (Some(bound), Some(pattern)) = (bound, pattern) else {
        super::perex_literal_bytes::split(&input, &needle, lim, &mut output, &mut budget, &memory)?;
        return Ok(output.value());
    };
    let mut copies = SpanCopies::new(&bound)?;
    let n = bound
        .with_view(|s| s.len_utf16())
        .map_err(EngineError::Subject)?;
    let m = pattern
        .with_view(|s| s.len_utf16())
        .map_err(EngineError::Subject)?;
    if m == 0 {
        for i in 0..n.min(lim) {
            push_span(&mut output, &mut copies, i, i + 1, &mut budget)?;
        }
        return Ok(output.value());
    }
    let mut end = 0;
    super::perex_literal_search::each_bound(
        &bound,
        &pattern,
        &mut budget,
        &memory,
        |position, budget| {
            push_span(&mut output, &mut copies, end, position, budget)?;
            end = position + m;
            Ok(output.len() == lim)
        },
    )?;
    if output.len() < lim {
        push_span(&mut output, &mut copies, end, n, &mut budget)?;
    }
    Ok(output.value())
}

pub(crate) extern "C" fn regexp_thunk(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    input: f64,
    limit: f64,
) -> f64 {
    api::finish(regexp(this.as_f64(), input, limit))
}

pub extern "C" fn js_string_split_js(receiver: f64, separator: f64, limit: f64) -> f64 {
    api::finish(string(receiver, separator, limit))
}
