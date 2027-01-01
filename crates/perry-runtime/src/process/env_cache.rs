//! The strings `process.env.X` answered, until the environment changes.
//!
//! Every write through the runtime moves one process-wide generation, after it
//! landed. A read takes the generation before it asks the environment, so an
//! answer that a write overtook is stored under the old generation and never
//! served. Native code that calls `setenv` itself moves nothing: a library that
//! is loaded at run time, or linked in through `perry.nativeLibrary`, turns the
//! table off for good.

use crate::string::StringHeader;
use crate::value::JSValue;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const ENTRIES: usize = 64;
static ENV_GENERATION: AtomicU64 = AtomicU64::new(1);
static FOREIGN_CODE: AtomicBool = AtomicBool::new(false);
/// No read may use the table: [`FOREIGN_CODE`], or `process.env` names another value.
static UNCACHED: AtomicBool = AtomicBool::new(false);

struct Entry {
    generation: u64,
    name: Box<[u8]>,
    value: f64,
}

crate::perry_thread_local! {
    static TABLE: RefCell<Vec<Option<Entry>>> = const { RefCell::new(Vec::new()) };
}

/// The environment of some thread changed; called after the change.
pub fn note_write() {
    ENV_GENERATION.fetch_add(1, Ordering::Release);
}

/// Another number after each [`note_write`].
pub fn generation() -> u64 {
    ENV_GENERATION.load(Ordering::Acquire)
}

/// A library was loaded that can call `setenv` itself.
pub(crate) fn note_foreign_code() {
    FOREIGN_CODE.store(true, Ordering::Release);
    UNCACHED.store(true, Ordering::Release);
}

/// The program wrote the property `process.env` itself.
pub(super) fn note_replaced() {
    UNCACHED.store(true, Ordering::Release);
}

/// Was [`note_foreign_code`] called?
pub(crate) fn foreign_code() -> bool {
    FOREIGN_CODE.load(Ordering::Acquire)
}

/// [`note_foreign_code`] for the crates that load libraries themselves, such
/// as SQLite extensions.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_note_foreign_code() {
    note_foreign_code();
}

unsafe fn name_bytes<'a>(name: *const StringHeader) -> &'a [u8] {
    std::slice::from_raw_parts(crate::string::string_data(name), (*name).byte_len as usize)
}

/// `read(name)`, or the answer it gave before.
///
/// # Safety
/// `name` is null or a live string.
pub(super) unsafe fn value(
    name: *const StringHeader,
    read: impl FnOnce(*const StringHeader) -> f64,
) -> f64 {
    // The instruments' census records each read (`snap_census::env_var`).
    if !crate::value::addr_class::is_above_handle_band(name as usize)
        || UNCACHED.load(Ordering::Acquire)
        || cfg!(perry_gc_instruments)
    {
        return read(name);
    }
    kept_or_read(name, read)
}

fn slot_of(name: &[u8]) -> usize {
    name.iter()
        .rev()
        .take(8)
        .fold(name.len(), |hash, &b| hash.wrapping_mul(31) ^ b as usize)
        % ENTRIES
}

unsafe fn kept_or_read(
    name: *const StringHeader,
    read: impl FnOnce(*const StringHeader) -> f64,
) -> f64 {
    let generation = ENV_GENERATION.load(Ordering::Acquire);
    let bytes = name_bytes(name);
    let at = slot_of(bytes);
    let known = TABLE.try_with(|table| match table.borrow().get(at) {
        Some(Some(e)) if e.generation == generation && *e.name == *bytes => Some(e.value),
        _ => None,
    });
    if let Ok(Some(value)) = known {
        return value;
    }
    // `read` allocates and can collect; the name is copied before it.
    let owned: Box<[u8]> = bytes.into();
    let value = read(name);
    let _ = TABLE.try_with(|table| {
        let mut table = table.borrow_mut();
        if table.is_empty() {
            table.resize_with(ENTRIES, || None);
        }
        table[at] = Some(Entry {
            generation,
            name: owned,
            value,
        });
    });
    value
}

pub(super) fn scan_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    // A collection during thread exit finds no table, and nothing reads it then.
    let _ = TABLE.try_with(|table| {
        for entry in table.borrow_mut().iter_mut().flatten() {
            if !JSValue::from_bits(entry.value.to_bits()).is_undefined() {
                visitor.visit_nanbox_f64_slot(&mut entry.value);
            }
        }
    });
}

/// [`value`] in every build: unit tests run with the instruments on.
#[cfg(test)]
pub(crate) unsafe fn test_keep(name: *const StringHeader, value: f64) -> f64 {
    kept_or_read(name, |_| value)
}

/// What the table holds for `name`, whatever its generation: other tests write
/// the environment at the same time.
#[cfg(test)]
pub(crate) fn test_kept(name: &str) -> Option<f64> {
    TABLE.with(|table| {
        let table = table.borrow();
        let entry = table.get(slot_of(name.as_bytes()))?.as_ref()?;
        (*entry.name == *name.as_bytes()).then_some(entry.value)
    })
}
