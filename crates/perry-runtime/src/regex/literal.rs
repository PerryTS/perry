//! A literal site owns immutable matcher data, never a RegExp instance.
//! Workers must not read or write the primary agent's image-global word:
//! each keeps its own data per site ([`AGENT_DATA`]), found by the number the
//! site got when a worker first evaluated it.
//! The word uses the existing mutable global-root contract, so both its
//! RegExpData edge and the data's string/program edges survive evacuation.
use super::{RegExpData, RegExpHeader};
use crate::gc::RuntimeHandleScope;
use crate::string::{StaticDispatchString, StringHeader};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};

/// Immortal codegen descriptor. The source/flags addresses name the module's
/// immutable static string descriptors (read-only data, valid in every agent
/// and on every object format; a string handle global may be thread-local,
/// and a thread-local's address cannot sit in static data). Only `data` is
/// mutable, through the global-root store contract. No source/flags loads
/// belong to a repeated evaluation.
#[repr(C)]
pub(crate) struct LiteralSite {
    pub(crate) pattern: *const StaticDispatchString,
    pub(crate) flags: *const StaticDispatchString,
    pub(crate) data: u64,
    /// This site's number among those a worker agent evaluated, or 0. Each
    /// worker keeps its own matcher data under it ([`AGENT_DATA`]).
    pub(crate) number: AtomicU64,
}

static WORKER_LITERAL_SITES: AtomicU64 = AtomicU64::new(0);

crate::perry_thread_local! {
    /// A worker agent's matcher data by site number: what `LiteralSite::data`
    /// is for the primary agent. Roots, visited by [`scan_agent_data`].
    static AGENT_DATA: RefCell<Vec<*const RegExpData>> = const { RefCell::new(Vec::new()) };
}

fn agent_data(number: u64) -> *const RegExpData {
    AGENT_DATA.with(|data| {
        let data = data.borrow();
        data.get(number as usize)
            .copied()
            .unwrap_or(std::ptr::null())
    })
}

fn scan_agent_data(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    AGENT_DATA.with(|data| {
        for slot in data.borrow_mut().iter_mut() {
            visitor.visit_raw_const_ptr_slot(slot);
        }
    });
}

/// The first evaluation of a site on this worker: build its matcher data and
/// keep it for the agent's life.
#[cold]
#[inline(never)]
fn agent_miss(
    site_number: &AtomicU64,
    pattern: *const StringHeader,
    flags: *const StringHeader,
) -> *mut RegExpHeader {
    let mut number = site_number.load(Ordering::Relaxed);
    if number == 0 {
        let fresh = WORKER_LITERAL_SITES.fetch_add(1, Ordering::Relaxed) + 1;
        number = match site_number.compare_exchange(0, fresh, Ordering::Relaxed, Ordering::Relaxed)
        {
            Ok(_) => fresh,
            Err(other) => other,
        };
    }
    let scope = RuntimeHandleScope::new();
    let data = super::perex_api::finish(super::perex_construct::new_data(&scope, pattern, flags));
    crate::gc::gc_register_mutable_root_scanner_named_once(
        "regex.worker_literals",
        scan_agent_data,
    );
    AGENT_DATA.with(|all| {
        let mut all = all.borrow_mut();
        if all.len() <= number as usize {
            all.resize(number as usize + 1, std::ptr::null());
        }
        data.with_mut_ptr::<RegExpData, _>(|data| unsafe {
            // GC_STORE_AUDIT(ROOT): `scan_agent_data` visits this slot.
            crate::gc::runtime_store_root_raw_mut_ptr_slot(
                &mut all[number as usize] as *mut *const RegExpData as *mut *mut RegExpData,
                data,
            );
        });
    });
    super::instance::new(|| agent_data(number))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_regexp_literal(site: i64) -> *mut RegExpHeader {
    let site = site as *mut LiteralSite;
    let word = unsafe { std::ptr::addr_of_mut!((*site).data) };
    if crate::agent::current_agent() == crate::agent::PRIMARY_AGENT {
        if unsafe { word.read() } != 0 {
            return super::instance::new(|| unsafe {
                (word.read() & crate::value::POINTER_MASK) as *const RegExpData
            });
        }
    } else {
        let number = unsafe { (*site).number.load(Ordering::Relaxed) };
        if !agent_data(number).is_null() {
            return super::instance::new(|| agent_data(number));
        }
    }
    literal_cold(site, word)
}

#[cold]
#[inline(never)]
fn literal_cold(site: *mut LiteralSite, word: *mut u64) -> *mut RegExpHeader {
    let scope = RuntimeHandleScope::new();
    let (pattern, flags) = unsafe {
        let born = |text: *const StaticDispatchString| {
            crate::string::js_string_from_wtf8_bytes((*text).bytes, (*text).byte_len)
        };
        let pattern = scope.root_string_ptr(born((*site).pattern));
        (pattern, scope.root_string_ptr(born((*site).flags)))
    };
    pattern.with_const_ptr(|pattern| {
        flags.with_const_ptr(|flags| {
            if crate::agent::current_agent() != crate::agent::PRIMARY_AGENT {
                // Only the number: the primary agent may write `data` now.
                return agent_miss(unsafe { &(*site).number }, pattern, flags);
            }
            from_parts(pattern, flags, word as i64)
        })
    })
}

// The cold miss and runtime fixtures share exactly the same publication and
// birth. Runtime fixtures supply raw strings and an immortal mutable word.
pub(crate) fn from_parts(
    pattern: *const StringHeader,
    flags: *const StringHeader,
    site_word: i64,
) -> *mut RegExpHeader {
    if crate::agent::current_agent() != crate::agent::PRIMARY_AGENT {
        return super::perex_api::finish(super::perex_construct::new(pattern, flags));
    }
    let word = site_word as *mut u64;
    if unsafe { word.read() } == 0 {
        literal_miss(pattern, flags, word);
    }
    // The word is a registered global root: after the birth's allocation it
    // holds the data cell's current address.
    super::instance::new(|| unsafe {
        (word.read() & crate::value::POINTER_MASK) as *const RegExpData
    })
}

#[cold]
#[inline(never)]
fn literal_miss(pattern: *const StringHeader, flags: *const StringHeader, word: *mut u64) {
    // The site's immutable matcher data, built on first use whichever init
    // asks first: the SNAP census counts it as the runtime's.
    let _census = crate::snap_census::first_use();
    let scope = RuntimeHandleScope::new();
    let data = super::perex_api::finish(super::perex_construct::new_data(&scope, pattern, flags));
    data.with_mut_ptr::<RegExpData, _>(|data| unsafe {
        // The existing root-store barrier admits publication during an
        // incremental cycle. Registration exposes the mutable word to both
        // marking and evacuation rewriting; neither operation collects here.
        crate::gc::runtime_store_root_nanbox_f64_raw_slot(
            word.cast(),
            crate::value::js_nanbox_pointer(data as i64),
        );
        crate::gc::js_gc_register_global_root(word as i64);
    });
}

#[cfg(test)]
mod tests;
