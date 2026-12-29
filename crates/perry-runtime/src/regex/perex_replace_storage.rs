//! Traced lists and replacer calls for replacement and split. Native callback
//! slots are mutable roots; the output itself is built by `perex_output`.
use super::perex_api as api;
use super::perex_dispatch as dispatch;
use super::perex_memory::{MemoryBudget, Reservation, StorageError};
use super::perex_owner::HeapSubject;
use super::perex_runtime::{self as host, EngineError};
use super::perex_strings::read_error;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::string::StringHeader;
use crate::value::js_nanbox_string;
use perex::Budget;
use perex::binding::BoundSubject;
use perex::span::{BoundSpan, ReadProgress, Span};

pub(super) fn length(s: &RuntimeHandle<'_>) -> usize {
    s.with_const_ptr::<StringHeader, _>(|s| unsafe { (*s).utf16_len as usize })
}
/// The string a handle currently holds, NaN-boxed for an entry point that roots
/// its arguments.
pub(super) fn boxed(s: &RuntimeHandle<'_>) -> f64 {
    s.with_const_ptr::<StringHeader, _>(|s| js_nanbox_string(s as i64))
}
pub(super) fn text<'a>(
    scope: &'a RuntimeHandleScope,
    value: &RuntimeHandle<'_>,
) -> Result<RuntimeHandle<'a>, EngineError> {
    Ok(scope.root_string_ptr(dispatch::to_string(value)?))
}
pub(super) struct List<'a> {
    root: RuntimeHandle<'a>,
    count: usize,
}
impl<'a> List<'a> {
    pub(super) fn new(scope: &'a RuntimeHandleScope) -> Result<Self, EngineError> {
        Ok(Self {
            root: scope.root_raw_mut_ptr(api::caught(|| crate::array::js_array_alloc(0))?),
            count: 0,
        })
    }
    /// A list whose array is allocated by its first `push`: an operation that
    /// may collect nothing (a replace without a match) allocates nothing. The
    /// root holds null until then, which the collector skips. Only `push`,
    /// `len` and `get` below `len` may be used on it.
    pub(super) fn deferred(scope: &'a RuntimeHandleScope) -> Self {
        Self {
            root: scope.root_raw_mut_ptr(std::ptr::null_mut::<crate::array::ArrayHeader>()),
            count: 0,
        }
    }
    pub(super) fn len(&self) -> usize {
        self.count
    }
    pub(super) fn value(&self) -> f64 {
        self.root
            .with_const_ptr::<crate::array::ArrayHeader, _>(|array| {
                crate::value::js_nanbox_pointer(array as i64)
            })
    }
    pub(super) fn get(&self, index: usize) -> f64 {
        self.root
            .with_const_ptr(|array| crate::array::js_array_get_f64(array, index as u32))
    }
    /// Append one value. The list is an ordinary GC array, so it is bounded
    /// by what can be allocated, not by a count: the scratch limit is for
    /// native buffers, and a list's length follows the subject. A replacement
    /// producing more pieces than that limit's entries once threw a memory
    /// error on subjects Node replaces in a fraction of a second (#10164).
    pub(super) fn push(&mut self, value: f64, budget: &mut Budget) -> Result<(), EngineError> {
        host::charge(budget, 1)?;
        let scope = RuntimeHandleScope::new();
        let value = scope.root_nanbox_f64(value);
        if self
            .root
            .with_const_ptr(|p: *const crate::array::ArrayHeader| p.is_null())
        {
            let array = api::caught(|| crate::array::js_array_alloc(0))?;
            self.root.set_raw_mut_ptr(array);
        }
        let array = api::caught(|| {
            self.root.with_mut_ptr(|array| {
                crate::array::js_array_push_f64(array, value.get_nanbox_f64())
            })
        })?;
        self.root.set_raw_mut_ptr(array);
        self.count += 1;
        if self.count.is_multiple_of(api::QUANTUM) {
            host::poll()?;
        }
        Ok(())
    }

    /// `push` for a list no code outside this operation has seen yet, such as
    /// a `split` result still being built. Nothing can have frozen, sealed or
    /// wrapped it, so an append that fits its capacity stores in place and
    /// cannot throw; it skips the catch frame `push` sets up, which was about
    /// a tenth of a short `split`. An append that must grow takes `push`.
    pub(super) fn push_unseen(
        &mut self,
        value: f64,
        budget: &mut Budget,
    ) -> Result<(), EngineError> {
        let fits = self
            .root
            .with_const_ptr::<crate::array::ArrayHeader, _>(|array| unsafe {
                (*array).length < (*array).capacity
            });
        if !fits {
            return self.push(value, budget);
        }
        host::charge(budget, 1)?;
        let array = self
            .root
            .with_mut_ptr(|array| crate::array::js_array_push_f64(array, value));
        self.root.set_raw_mut_ptr(array);
        self.count += 1;
        if self.count.is_multiple_of(api::QUANTUM) {
            host::poll()?;
        }
        Ok(())
    }
}

/// Call `method` with `values` as its arguments.
///
/// The values are copied into native cells and the cells are rooted before
/// anything can allocate, so a caller passes values it read from its handles
/// immediately before this call. No JS array is built, except the one a Proxy
/// method's `apply` trap receives (`invoke`).
pub(super) fn call_values(
    method: &RuntimeHandle<'_>,
    receiver: &RuntimeHandle<'_>,
    values: &[f64],
    memory: &MemoryBudget,
) -> Result<f64, EngineError> {
    let mut slots = Vec::<std::cell::UnsafeCell<f64>>::new();
    slots
        .try_reserve_exact(values.len())
        .map_err(|_| StorageError::Allocation)?;
    slots.extend(values.iter().copied().map(std::cell::UnsafeCell::new));
    let scope = RuntimeHandleScope::new();
    // SAFETY: `slots` is neither moved nor dropped before the guard.
    let rooted = unsafe { scope.root_cells(&slots) };
    let result = invoke(method, receiver, &slots, memory);
    drop(rooted);
    drop(scope);
    result
}

/// Call `method` with the arguments held in `cells`, which the caller has
/// rooted. A Proxy's `apply` trap observes its arguments as an array, so only
/// that call builds one, from the cells at the moment of the call; every
/// other callee receives the cells themselves as its argument vector.
pub(super) fn invoke(
    method: &RuntimeHandle<'_>,
    receiver: &RuntimeHandle<'_>,
    cells: &[std::cell::UnsafeCell<f64>],
    memory: &MemoryBudget,
) -> Result<f64, EngineError> {
    let reservation = Reservation::new(
        memory,
        cells.len().checked_mul(8).ok_or(StorageError::Limit)?,
    )?;
    let result = if crate::proxy_hooks::proxy_is_proxy(method.get_nanbox_f64()) == 1 {
        proxy_call(method, receiver, cells)
    } else {
        call_slots(method, receiver, cells)
    };
    drop(reservation);
    result
}

fn proxy_call(
    method: &RuntimeHandle<'_>,
    receiver: &RuntimeHandle<'_>,
    cells: &[std::cell::UnsafeCell<f64>],
) -> Result<f64, EngineError> {
    // SAFETY (all cell reads): the caller roots the cells for this call.
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        let mut arguments = Vec::new();
        arguments
            .try_reserve_exact(cells.len())
            .map_err(|_| StorageError::Allocation)?;
        arguments.extend(cells.iter().map(|cell| unsafe { *cell.get() }));
        return dispatch::call_host(method, receiver, &arguments);
    }
    let count = u32::try_from(cells.len()).map_err(|_| StorageError::Limit)?;
    let scope = RuntimeHandleScope::new();
    let array = scope.root_raw_mut_ptr(api::caught(|| crate::array::js_array_alloc(count))?);
    for cell in cells {
        let next = api::caught(|| {
            array.with_mut_ptr(|array| {
                crate::array::js_array_push_f64(array, unsafe { *cell.get() })
            })
        })?;
        array.set_raw_mut_ptr(next);
    }
    let arguments = array.with_const_ptr::<crate::array::ArrayHeader, _>(|array| {
        crate::value::js_nanbox_pointer(array as i64)
    });
    api::caught(|| {
        crate::proxy_hooks::proxy_apply(
            method.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
            arguments,
        )
    })
}

/// A snapshot of the already registered mutable slots crosses the native
/// boundary; native invocation roots its own copy before calling author code.
/// No borrowed subject/program views cross this boundary, and the existing
/// Perex reservation/charging stays in the operation that owns the slots.
fn call_slots(
    method: &RuntimeHandle<'_>,
    receiver: &RuntimeHandle<'_>,
    slots: &[std::cell::UnsafeCell<f64>],
) -> Result<f64, EngineError> {
    api::caught(|| unsafe {
        crate::closure::native_call_value_this(
            method.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(receiver.get_nanbox_f64()),
            slots.as_ptr().cast(),
            slots.len(),
        )
    })
}

/// Arguments for a replacer call, produced straight into native cells.
///
/// The cells are rooted *before* any argument is produced, so a value is a
/// traced root from the moment it is written and producing the next one may
/// allocate, run user code (an exec result's getters, ToString) and collect
/// freely. The buffer is reused for every match of one operation; it is
/// resized only between matches, while none of its cells is rooted. A Proxy
/// replacer still receives an array, built at the call (`invoke`).
pub(super) struct NativeArgs {
    slots: Vec<std::cell::UnsafeCell<f64>>,
}

impl NativeArgs {
    pub(super) fn new(count: usize) -> Result<Self, EngineError> {
        let mut args = Self { slots: Vec::new() };
        args.reset(count)?;
        Ok(args)
    }

    /// Make the buffer `count` cells of `undefined`. Must not run while a
    /// scope still roots the cells: the buffer may move.
    pub(super) fn reset(&mut self, count: usize) -> Result<(), EngineError> {
        self.slots.clear();
        self.slots
            .try_reserve_exact(count)
            .map_err(|_| StorageError::Allocation)?;
        self.slots.resize_with(count, || {
            std::cell::UnsafeCell::new(f64::from_bits(crate::value::TAG_UNDEFINED))
        });
        Ok(())
    }

    /// Root every cell in `scope`, until the guard is dropped.
    ///
    /// # Safety
    /// The buffer is not reset, moved or dropped before the guard is dropped,
    /// and every cell holds a value the collector may trace (`reset` leaves
    /// `undefined`; `set` writes the rest).
    pub(super) unsafe fn root<'s>(
        &self,
        scope: &'s RuntimeHandleScope,
    ) -> crate::gc::HeldBuffer<'s> {
        // SAFETY: as this function's. The guard borrows the scope only: `set`
        // stores through a shared borrow while it is alive.
        unsafe {
            let cells: &'s [std::cell::UnsafeCell<f64>] =
                std::slice::from_raw_parts(self.slots.as_ptr(), self.slots.len());
            scope.root_cells(cells)
        }
    }

    /// Store an argument into a rooted cell.
    pub(super) fn set(&self, index: usize, value: f64) {
        unsafe {
            *self.slots[index].get() = value;
        }
    }

    pub(super) fn cells(&self) -> &[std::cell::UnsafeCell<f64>] {
        &self.slots
    }
}

/// Call an ordinary or Proxy replacer with the arguments produced by `fill`
/// directly into `args`.
///
/// Every slot is reset to `undefined` and bound before `fill` runs, so an
/// argument `fill` does not write stays `undefined` (an unset capture), and one
/// it does write is rooted immediately. `fill` may therefore allocate between
/// arguments, which is what producing a match's capture strings does.
pub(super) fn call_native(
    method: &RuntimeHandle<'_>,
    receiver: &RuntimeHandle<'_>,
    args: &mut NativeArgs,
    memory: &MemoryBudget,
    fill: impl FnOnce(&mut dyn FnMut(usize, f64)) -> Result<(), EngineError>,
) -> Result<f64, EngineError> {
    let count = args.slots.len();
    args.reset(count)?;
    let scope = RuntimeHandleScope::new();
    // SAFETY: `args` is borrowed until the guard is dropped below.
    let rooted = unsafe { args.root(&scope) };
    let args = &*args;
    fill(&mut |i, value| args.set(i, value))?;
    let result = invoke(method, receiver, args.cells(), memory);
    drop(rooted);
    drop(scope);
    result
}

/// How many units of output pieces a replacement or split appends between GC
/// safepoint polls, each piece counting one more unit.
///
/// Polling per piece ran the whole budgeted trigger ladder (~436
/// instructions, no cheap "nothing is due" precheck) for a handful of units
/// each. Polling far less often costs peak RSS where the pieces come with
/// garbage (a replacer's strings): at `api::QUANTUM` (4096) it was +13.2%
/// median on an allocating replace at n=1,000,000, over the accepted +10%
/// budget. This value is therefore a measured trade: small enough to keep the
/// collector's openings, large enough that a piece of two or three units no
/// longer buys a poll of its own.
pub(super) const POLL_UNITS: usize = 512;

/// A reusable original-input reader. A read retains only Perex offsets across
/// collection, and adjacent reads do not repeat the initial Unicode seek.
pub(super) struct Units<'a, 's> {
    reader: BoundSpan<'a, HeapSubject<'s>>,
    since_poll: usize,
}
impl<'a, 's> Units<'a, 's> {
    pub(super) fn new(input: &'a BoundSubject<HeapSubject<'s>>) -> Result<Self, EngineError> {
        Ok(Self {
            reader: BoundSpan::new(input, Span::new(0, 0).unwrap())
                .map_err(|e| read_error(e, |n| match n {}))?,
            since_poll: 0,
        })
    }
    pub(super) fn at(&mut self, index: usize, budget: &mut Budget) -> Result<u16, EngineError> {
        self.reader
            .retarget(Span::new(index, index.checked_add(1).ok_or(StorageError::Limit)?).unwrap())
            .map_err(|e| read_error(e, |n| match n {}))?;
        let mut result = None;
        loop {
            let progress = self
                .reader
                .try_fold(api::QUANTUM, budget, |unit| {
                    result = Some(unit);
                    Ok::<_, EngineError>(())
                })
                .map_err(|e| read_error(e, |e| e))?;
            if progress == ReadProgress::Complete {
                break;
            }
            host::poll()?;
        }
        self.since_poll += 1;
        if self.since_poll == api::QUANTUM {
            self.since_poll = 0;
            host::poll()?;
        }
        result.ok_or(EngineError::InvalidSpan)
    }
}
