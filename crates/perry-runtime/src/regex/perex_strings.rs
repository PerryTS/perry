//! Materialize exact UTF-16 capture spans into final Perry string storage.
//! Input is traversed in place; no UTF-16 buffer or temporary substring exists.

use super::perex_memory::StorageError;
use super::perex_owner::{GcProgram, HeapSubject, OwnerError};
use super::perex_runtime::EngineError;
use crate::gc::RuntimeHandleScope;
use crate::string::{StringHeader, STRING_FLAG_HAS_LONE_SURROGATES, STRING_FLAG_WTF8_VALIDATED};
use perex::binding::{BoundProgram, BoundSubject};
use perex::executor::ExecError;
use perex::input::Position;
use perex::span::{BoundSpan, ReadError, ReadProgress, Span};
use perex::Budget;
use std::mem::MaybeUninit;

pub(crate) fn read_error<E>(
    error: ReadError<OwnerError, E>,
    consumer: impl FnOnce(E) -> EngineError,
) -> EngineError {
    match error {
        ReadError::Subject(error) => EngineError::Subject(error),
        ReadError::InvalidSpan => EngineError::InvalidSpan,
        ReadError::InvalidQuantum => EngineError::InvalidQuantum,
        ReadError::ChangedPosition | ReadError::Failed => {
            EngineError::Execution(ExecError::ChangedResources)
        }
        ReadError::WorkLimit => EngineError::Execution(ExecError::WorkLimit),
        ReadError::Consumer(error) => consumer(error),
    }
}

/// Only scalar counters and at most one pending high surrogate survive a poll.
/// A pending high surrogate is emitted alone unless the next captured unit is
/// low. A pair split by the capture boundary is therefore preserved exactly.
#[derive(Default)]
pub(super) struct Encoder {
    pending: Option<u16>,
    pub(super) bytes: usize,
    pub(super) units: usize,
    pub(super) flags: u32,
}

impl Encoder {
    fn point(
        &mut self,
        point: u32,
        limit: usize,
        emit: &mut impl FnMut(&[u8]) -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        let mut bytes = [0; 4];
        let len = if point < 0x80 {
            bytes[0] = point as u8;
            1
        } else if point < 0x800 {
            bytes[0] = 0xc0 | (point >> 6) as u8;
            bytes[1] = 0x80 | (point & 63) as u8;
            2
        } else if point < 0x10000 {
            bytes[0] = 0xe0 | (point >> 12) as u8;
            bytes[1] = 0x80 | ((point >> 6) & 63) as u8;
            bytes[2] = 0x80 | (point & 63) as u8;
            3
        } else {
            bytes[0] = 0xf0 | (point >> 18) as u8;
            bytes[1] = 0x80 | ((point >> 12) & 63) as u8;
            bytes[2] = 0x80 | ((point >> 6) & 63) as u8;
            bytes[3] = 0x80 | (point & 63) as u8;
            4
        };
        let total = self
            .bytes
            .checked_add(len)
            .filter(|&n| n <= limit)
            .ok_or(StorageError::Limit)?;
        emit(&bytes[..len])?;
        self.bytes = total;
        self.units += if point > 0xffff { 2 } else { 1 };
        if (0xd800..=0xdfff).contains(&point) {
            self.flags |= STRING_FLAG_HAS_LONE_SURROGATES;
        }
        Ok(())
    }

    pub(super) fn push(
        &mut self,
        unit: u16,
        limit: usize,
        emit: &mut impl FnMut(&[u8]) -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        if let Some(high) = self.pending.take() {
            if (0xdc00..=0xdfff).contains(&unit) {
                let point = 0x10000 + ((u32::from(high) - 0xd800) << 10) + u32::from(unit) - 0xdc00;
                return self.point(point, limit, emit);
            }
            self.point(u32::from(high), limit, emit)?;
        }
        if (0xd800..=0xdbff).contains(&unit) {
            self.pending = Some(unit);
            Ok(())
        } else {
            self.point(u32::from(unit), limit, emit)
        }
    }

    pub(super) fn finish(
        &mut self,
        limit: usize,
        emit: &mut impl FnMut(&[u8]) -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        if let Some(high) = self.pending.take() {
            self.point(u32::from(high), limit, emit)?;
        }
        Ok(())
    }
}

/// Return one new heap string under the usual runtime factory contract: the
/// caller must root/store the returned pointer before its next allocation.
/// A private scope releases an unfinished output root on error or unwinding.
/// Both passes charge the same work budget. Each borrow reads at most quantum
/// units, including initial seeking, and output headers describe only the
/// initialized, valid WTF-8 prefix whenever collection is possible.
pub(crate) fn copy_span(
    subject: &BoundSubject<HeapSubject<'_>>,
    span: Span,
    budget: &mut Budget,
    max_output_bytes: usize,
    quantum: usize,
    poll: &mut impl FnMut() -> Result<(), EngineError>,
) -> Result<*mut StringHeader, EngineError> {
    copy_span_near(subject, span, None, budget, max_output_bytes, quantum, poll)
}

/// `copy_span`, with both reader passes seeking to the span from `near` when
/// that is closer than either end. Materializing a match's captures from its
/// search's position seeks back by at most the match length (#10164). `near`
/// has the same same-binding requirement as `perex_runtime::find_near`.
pub(crate) fn copy_span_near(
    subject: &BoundSubject<HeapSubject<'_>>,
    span: Span,
    near: Option<Position>,
    budget: &mut Budget,
    max_output_bytes: usize,
    quantum: usize,
    poll: &mut impl FnMut() -> Result<(), EngineError>,
) -> Result<*mut StringHeader, EngineError> {
    let reader = || {
        match near {
            Some(near) => BoundSpan::new_near(subject, span, near),
            None => BoundSpan::new(subject, span),
        }
        .map_err(|e| read_error(e, |never| match never {}))
    };
    if let Some(output) = copy_ascii_span(subject, span, budget, max_output_bytes, poll)? {
        return Ok(output);
    }
    let mut readers = [reader()?, reader()?];
    copy_units(
        Some(span.len()),
        budget,
        max_output_bytes,
        quantum,
        poll,
        |pass, quantum, budget, consume| {
            readers[pass]
                .try_fold(quantum, budget, consume)
                .map_err(|e| read_error(e, |error| error))
        },
    )
}

/// The span as one byte copy, when the subject is ASCII: its UTF-16 offsets
/// are then byte offsets, and its bytes are already the output's encoding.
/// Decoding and re-encoding it unit by unit, twice, was most of materializing
/// an `exec` result's captures (#10166). `None` for any other subject.
fn copy_ascii_span(
    subject: &BoundSubject<HeapSubject<'_>>,
    span: Span,
    budget: &mut Budget,
    max_output_bytes: usize,
    poll: &mut impl FnMut() -> Result<(), EngineError>,
) -> Result<Option<*mut StringHeader>, EngineError> {
    let Some(length) = subject
        .with_view(|input| input.ascii_bytes().map(|bytes| bytes.len()))
        .map_err(EngineError::Subject)?
    else {
        return Ok(None);
    };
    if span.end() > length {
        return Err(EngineError::InvalidSpan);
    }
    let units = span.len();
    let limit = max_output_bytes.min(
        u32::MAX as usize - crate::gc::GC_HEADER_SIZE - std::mem::size_of::<StringHeader>() - 7,
    );
    if units > limit || units > crate::string::MAX_STRING_LENGTH {
        return Err(StorageError::Limit.into());
    }
    // The same charge a unit-by-unit read of the span makes.
    super::perex_runtime::charge(budget, units)?;
    poll()?;
    let scope = RuntimeHandleScope::new();
    let capacity = units as u32;
    let (output, _) = crate::string::string_storage_alloc(capacity);
    // The header publishes an empty (proven) prefix until the copy below
    // completes. No GC occurs before the root.
    unsafe {
        crate::string::init_string_header(output, 0, 0, capacity, 0, STRING_FLAG_WTF8_VALIDATED);
    }
    let output = scope.root_string_ptr(output);
    output.with_mut_ptr::<StringHeader, _>(|header| {
        // Reacquire both bases inside one scope that neither allocates nor
        // collects.
        subject
            .with_view(|input| {
                let bytes = input.ascii_bytes().ok_or(EngineError::InvalidSpan)?;
                let source = bytes
                    .get(span.start()..span.end())
                    .ok_or(EngineError::InvalidSpan)?;
                let data = unsafe {
                    std::slice::from_raw_parts_mut(
                        crate::string::string_data(header) as *mut MaybeUninit<u8>,
                        capacity as usize,
                    )
                };
                for (slot, &byte) in data.iter_mut().zip(source) {
                    // GC_STORE_AUDIT(POINTER_FREE): ASCII payload bytes of a string under construction.
                    slot.write(byte);
                }
                // Every byte of an ASCII subject is ASCII: the proof is free.
                unsafe {
                    crate::string::init_string_header(
                        header,
                        capacity,
                        capacity,
                        capacity,
                        0,
                        STRING_FLAG_WTF8_VALIDATED,
                    );
                }
                Ok::<(), EngineError>(())
            })
            .map_err(EngineError::Subject)?
    })?;
    Ok(Some(
        output.with_mut_ptr::<StringHeader, _>(|output| output),
    ))
}

/// Two reusable original-string cursors for a sequence of final substrings.
/// Each pass retains its own position, so adjacent split pieces do not seek
/// repeatedly from the beginning of a non-ASCII input. Only offsets survive GC.
pub(super) struct SpanCopies<'a, 's> {
    readers: [BoundSpan<'a, HeapSubject<'s>>; 2],
    /// The subject, when it is ASCII: a piece is then one byte copy, as
    /// `copy_ascii_span` makes for a capture, instead of two unit-by-unit
    /// passes and two polls.
    ascii: Option<&'a BoundSubject<HeapSubject<'s>>>,
    stride: super::perex_runtime::PieceStride,
}

impl<'a, 's> SpanCopies<'a, 's> {
    pub(super) fn new(subject: &'a BoundSubject<HeapSubject<'s>>) -> Result<Self, EngineError> {
        let empty = Span::new(0, 0).unwrap();
        let ascii = subject
            .with_view(|input| input.ascii_bytes().is_some())
            .map_err(EngineError::Subject)?;
        Ok(Self {
            readers: [
                BoundSpan::new(subject, empty).map_err(|e| read_error(e, |n| match n {}))?,
                BoundSpan::new(subject, empty).map_err(|e| read_error(e, |n| match n {}))?,
            ],
            ascii: ascii.then_some(subject),
            stride: super::perex_runtime::PieceStride::new(),
        })
    }

    /// A final JS value may use Perry's inline string representation. Returning
    /// a heap pointer forced even a one-byte split piece to allocate.
    pub(super) fn copy_value(
        &mut self,
        start: usize,
        end: usize,
        budget: &mut Budget,
    ) -> Result<f64, EngineError> {
        let span = Span::new(start, end).ok_or(EngineError::InvalidSpan)?;
        if let Some(subject) = self.ascii {
            if let Some(value) = short_ascii_span(subject, span, budget)? {
                // The scalar value owns its bytes before a poll may move the
                // subject. Keep the same piece stride as heap copies.
                self.stride.tick(span.len())?;
                return Ok(value);
            }
        }
        self.copy(start, end, budget)
            .map(|text| crate::value::js_nanbox_string(text as i64))
    }

    pub(super) fn copy(
        &mut self,
        start: usize,
        end: usize,
        budget: &mut Budget,
    ) -> Result<*mut StringHeader, EngineError> {
        let span = Span::new(start, end).ok_or(EngineError::InvalidSpan)?;
        if let Some(subject) = self.ascii {
            // One poll per `POLL_UNITS` units of pieces rather than two per
            // piece; the copy itself allocates through the ordinary path.
            let due = self.stride.due(span.len());
            let mut poll = || {
                if due {
                    super::perex_runtime::poll()
                } else {
                    Ok(())
                }
            };
            if let Some(output) = copy_ascii_span(
                subject,
                span,
                budget,
                super::perex_api::OUTPUT_BYTES,
                &mut poll,
            )? {
                return Ok(output);
            }
        }
        for reader in &mut self.readers {
            reader
                .retarget(span)
                .map_err(|e| read_error(e, |n| match n {}))?;
        }
        copy_units(
            Some(span.len()),
            budget,
            super::perex_api::OUTPUT_BYTES,
            super::perex_api::QUANTUM,
            &mut super::perex_runtime::poll,
            |pass, quantum, budget, consume| {
                self.readers[pass]
                    .try_fold(quantum, budget, consume)
                    .map_err(|e| read_error(e, |e| e))
            },
        )
    }
}

/// Copy a short ASCII span into an immediate value, with no allocation and
/// no borrowed storage escaping the view. Non-ASCII captures keep the exact
/// UTF-16 copying path, including lone surrogate boundaries.
pub(super) fn short_ascii_span(
    subject: &BoundSubject<HeapSubject<'_>>,
    span: Span,
    budget: &mut Budget,
) -> Result<Option<f64>, EngineError> {
    if span.len() > crate::value::SHORT_STRING_MAX_LEN {
        return Ok(None);
    }
    let value = subject
        .with_view(|input| {
            let Some(bytes) = input.ascii_bytes() else {
                return Ok::<Option<f64>, EngineError>(None);
            };
            let bytes = bytes
                .get(span.start()..span.end())
                .ok_or(EngineError::InvalidSpan)?;
            Ok(crate::value::JSValue::try_short_string(bytes)
                .map(|value| f64::from_bits(value.bits())))
        })
        .map_err(EngineError::Subject)??;
    if value.is_some() {
        super::perex_runtime::charge(budget, span.len())?;
    }
    Ok(value)
}

/// Exec captures are final JS values too; small ASCII matches do not need a
/// heap string. Retain the capture-copy poll and its cancellation semantics.
pub(super) fn copy_span_value_near(
    subject: &BoundSubject<HeapSubject<'_>>,
    span: Span,
    near: Option<Position>,
    budget: &mut Budget,
    max_output_bytes: usize,
    quantum: usize,
    poll: &mut impl FnMut() -> Result<(), EngineError>,
) -> Result<f64, EngineError> {
    if span.len() <= max_output_bytes && quantum != 0 {
        if let Some(value) = short_ascii_span(subject, span, budget)? {
            poll()?;
            return Ok(value);
        }
    }
    copy_span_near(subject, span, near, budget, max_output_bytes, quantum, poll)
        .map(|text| crate::value::js_nanbox_string(text as i64))
}

/// Decode a packed program name directly into its final string. No native
/// name copy or program view survives an allocation, poll or object update.
pub(crate) fn copy_name(
    program: &BoundProgram<GcProgram<'_>>,
    index: usize,
    budget: &mut Budget,
    max_output_bytes: usize,
    quantum: usize,
    poll: &mut impl FnMut() -> Result<(), EngineError>,
) -> Result<*mut StringHeader, EngineError> {
    let units = program
        .with_view(|p| p.named_group(index).map(|n| n.name_units().len()))
        .map_err(EngineError::Program)?
        .ok_or(EngineError::InvalidSpan)?;
    let mut offsets = [0usize; 2];
    copy_units(
        Some(units),
        budget,
        max_output_bytes,
        quantum,
        poll,
        |pass, quantum, budget, consume| {
            program
                .with_view(|p| {
                    let name = p.named_group(index).ok_or(EngineError::InvalidSpan)?;
                    for unit in name.name_units().skip(offsets[pass]).take(quantum) {
                        super::perex_runtime::charge(budget, 1)?;
                        consume(unit)?;
                        offsets[pass] += 1;
                    }
                    Ok(if offsets[pass] == units {
                        ReadProgress::Complete
                    } else {
                        ReadProgress::Pending
                    })
                })
                .map_err(EngineError::Program)?
        },
    )
}

pub(super) fn copy_units(
    unit_count: Option<usize>,
    budget: &mut Budget,
    max_output_bytes: usize,
    quantum: usize,
    poll: &mut impl FnMut() -> Result<(), EngineError>,
    mut read: impl FnMut(
        usize,
        usize,
        &mut Budget,
        &mut dyn FnMut(u16) -> Result<(), EngineError>,
    ) -> Result<ReadProgress, EngineError>,
) -> Result<*mut StringHeader, EngineError> {
    if quantum == 0 {
        return Err(EngineError::InvalidQuantum);
    }
    if unit_count.is_some_and(|n| n > crate::string::MAX_STRING_LENGTH) {
        return Err(StorageError::Limit.into());
    }
    let limit = max_output_bytes.min(
        u32::MAX as usize - crate::gc::GC_HEADER_SIZE - std::mem::size_of::<StringHeader>() - 7,
    );
    poll()?;
    let mut measured = Encoder::default();
    loop {
        match read(0, quantum, budget, &mut |unit| {
            measured.push(unit, limit, &mut |_| Ok(()))
        })? {
            ReadProgress::Pending => poll()?,
            ReadProgress::Complete => break,
        }
    }
    measured.finish(limit, &mut |_| Ok(()))?;
    if unit_count.is_some_and(|n| measured.units != n) {
        return Err(EngineError::InvalidSpan);
    }
    if measured.units > crate::string::MAX_STRING_LENGTH {
        return Err(StorageError::Limit.into());
    }
    poll()?;
    let scope = RuntimeHandleScope::new();
    let capacity = measured.bytes as u32;
    let (output, _) = crate::string::string_storage_alloc(capacity);
    // Unwritten capacity remains uninitialized. The header publishes an empty
    // (proven) prefix until complete points have been written. No GC occurs
    // before root.
    unsafe {
        crate::string::init_string_header(output, 0, 0, capacity, 0, STRING_FLAG_WTF8_VALIDATED);
    }
    let output = scope.root_string_ptr(output);
    let mut encoded = Encoder::default();
    let mut offset = 0usize;
    loop {
        let progress = output.with_mut_ptr::<StringHeader, _>(|header| {
            // Reacquire BOTH bases for each bounded step. The owner getters
            // and fold perform no allocation or collection inside this scope.
            let data = unsafe {
                std::slice::from_raw_parts_mut(
                    crate::string::string_data(header) as *mut MaybeUninit<u8>,
                    capacity as usize,
                )
            };
            let mut emit = |bytes: &[u8]| {
                let end = offset.checked_add(bytes.len()).ok_or(StorageError::Limit)?;
                let target = data.get_mut(offset..end).ok_or(StorageError::Limit)?;
                for (slot, &byte) in target.iter_mut().zip(bytes) {
                    // GC_STORE_AUDIT(POINTER_FREE): UTF-8 payload bytes of a string under construction.
                    slot.write(byte);
                }
                offset = end;
                Ok(())
            };
            let progress = read(1, quantum, budget, &mut |unit| {
                encoded.push(unit, limit, &mut emit)
            });
            let progress = match progress {
                Ok(ReadProgress::Complete) => encoded
                    .finish(limit, &mut emit)
                    .map(|()| ReadProgress::Complete),
                other => other,
            };
            // The encoder writes canonical WTF-8 (a high surrogate followed by
            // a low one is always joined), so the written prefix carries the
            // encoding proof; `flags` adds only the lone-surrogate bit.
            unsafe {
                crate::string::init_string_header(
                    header,
                    encoded.units as u32,
                    encoded.bytes as u32,
                    capacity,
                    0,
                    STRING_FLAG_WTF8_VALIDATED | encoded.flags,
                );
            }
            progress
        })?;
        if progress == ReadProgress::Complete {
            break;
        }
        poll()?;
    }
    if encoded.bytes != measured.bytes
        || encoded.units != measured.units
        || encoded.flags != measured.flags
        || offset != measured.bytes
    {
        return Err(EngineError::InvalidSpan);
    }
    Ok(output.with_mut_ptr::<StringHeader, _>(|output| output))
}
