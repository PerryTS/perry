//! Numeric Fetch handles are weak owners during full-heap traces. Minors
//! retain their heap edges because an old JS owner need not be visited.
//! Registry ids stay ABI-compatible and are recycled only after a full trace
//! proves them unreachable. Each mutator sweeps only the ids it allocated.
//!
//! **Young ids.** A native function can hold a freshly allocated id in a Rust
//! local, unpublished, across a GC-allocating call (`alloc_blob` followed by
//! `js_promise_resolve`, say). Rust frames are not precise roots, so an id
//! must survive the first full trace that begins after its birth: ids born
//! since the previous trace began are "young", and the Fetch root scanner
//! visits them as strong roots during full marking (initial root scan and
//! final remark), which also marks their edges through [`observe`]. Ids born
//! while a trace runs are never released by that trace. A native frame that
//! keeps an id unpublished across more than one full trace — a loop calling
//! back into user JS — must pin it (`pin_handles` or a handle scope).
//!
//! **Pacing.** Handle ids carry no GC payload, so registry growth alone never
//! reaches the heap's own triggers. A full trace is requested when this
//! mutator's owned-id count reaches `trigger_at`: what every trace left, and as
//! many again as it proved reachable (never below [`MIN_TRIGGER`]), so reclamation
//! work is amortised against growth rather than paid every N allocations regardless
//! of heap size. An id the trace only kept because it is young pays for none: were it
//! counted, the ids born inside each marking cycle would move the next trigger up
//! by their number, without end. `alloc_fetch_handle_id` additionally asks for traces while the
//! process-wide band is nearly exhausted.
//!
//! **Locking.** A collection runs on the allocating thread and, through this
//! module and `super::gc`, locks `FETCH_RESPONSES`, `REQUEST_REGISTRY`,
//! `BLOB_REGISTRY`, `FORM_DATA_REGISTRY`,
//! `FREE_FETCH_HANDLE_IDS` and the object-URL table. `std::sync::Mutex` is not
//! reentrant, so no site may hold one of those guards across a GC allocation
//! or a throw: copy what it needs out, drop the guard, then allocate.
//! `tests::no_registry_guard_is_held_across_an_allocation` enforces the shape.
use super::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::ffi::c_void;

type Mark = extern "C" fn(u64, *mut c_void);
unsafe extern "C" {
    fn perry_ffi_gc_request_handle_collection(grown: usize, left: usize);
}

/// Owned-id count below which registry growth never requests a full trace.
pub(super) const MIN_TRIGGER: usize = 4096;
/// Fresh ids left in the process-wide band below which allocation keeps
/// requesting full traces (every [`BAND_RESERVE_STRIDE`] fresh ids).
const BAND_RESERVE: usize = 65536;
const BAND_RESERVE_STRIDE: usize = 1024;

struct Epoch {
    /// Ids born since the most recent full trace began.
    born: HashSet<usize>,
    /// Ids born between the previous trace's start and the current one's.
    young: HashSet<usize>,
    /// `Some` while a full trace runs: the ids observed reachable so far.
    live: Option<HashSet<usize>>,
    /// Owned-id count at which the next full trace is requested.
    trigger_at: usize,
    /// This mutator has registered its scanner and trace hook.
    hooked: bool,
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod lifecycle_tests;

thread_local! {
    /// Completed full traces on this mutator; lets tests assert that the
    /// collection they arranged really ran.
    #[cfg(test)]
    static FULL_TRACES: Cell<usize> = const { Cell::new(0) };
    static OWNED: RefCell<OwnedHandles> = RefCell::new(OwnedHandles::default());
    static EPOCH: RefCell<Epoch> = RefCell::new(Epoch {
        born: HashSet::new(),
        young: HashSet::new(),
        live: None,
        trigger_at: MIN_TRIGGER,
        hooked: false,
    });
}

pub(super) fn register(id: usize) {
    if !EPOCH.with(|epoch| std::mem::replace(&mut epoch.borrow_mut().hooked, true)) {
        // Once per thread: the scanner and the trace hook are per-mutator.
        gc::ensure_gc_registered();
        crate::streams::register_handle_trace();
    }
    let owned = OWNED.with(|owned| {
        let mut owned = owned.borrow_mut();
        owned.insert(id);
        owned.len()
    });
    let request = EPOCH.with(|epoch| {
        let mut epoch = epoch.borrow_mut();
        epoch.born.insert(id);
        if owned < epoch.trigger_at {
            return false;
        }
        // Re-arm rather than re-request on every allocation; a request that
        // no full trace answers is repeated MIN_TRIGGER ids later.
        epoch.trigger_at = owned + MIN_TRIGGER;
        true
    });
    if request {
        request_full_trace();
    }
}

/// Ask for a full trace at the next safe poll. Never collects synchronously:
/// callers may hold registry locks. The next id allocation serves it
/// (`gc::handle_birth_point`), or any cell allocation.
pub(super) fn request_full_trace() {
    let grown = EPOCH.with(|epoch| epoch.borrow().born.len());
    let fresh = FETCH_HANDLE_ID_END - *NEXT_FETCH_HANDLE_ID.lock().unwrap();
    let left = fresh + FREE_FETCH_HANDLE_IDS.lock().unwrap().len();
    unsafe { perry_ffi_gc_request_handle_collection(grown, left) };
}

/// Does the next full trace release `id` if it meets no word that names it? An id
/// born since the last one is young there.
pub(super) fn next_trace_judges(id: usize) -> bool {
    EPOCH.with(|epoch| !epoch.borrow().born.contains(&id))
}

/// Called for every id taken fresh from the band (not from the free list).
pub(super) fn note_fresh_band_id(id: usize) {
    if FETCH_HANDLE_ID_END - id <= BAND_RESERVE && id.is_multiple_of(BAND_RESERVE_STRIDE) {
        request_full_trace();
    }
}

pub(super) fn owns(id: usize) -> bool {
    OWNED
        .try_with(|owned| owned.borrow().contains(&id))
        .unwrap_or(false)
}

/// Young and in-trace-born ids, visited as strong roots by the Fetch scanner
/// during full marking (see the module doc).
pub(super) fn visit_young_handles<V: gc::FetchRootVisitor>(visitor: &mut V) {
    // Snapshot first: visiting re-enters `observe`, which borrows EPOCH.
    let ids: Vec<usize> = EPOCH.with(|epoch| {
        let epoch = epoch.borrow();
        epoch
            .young
            .iter()
            .chain(epoch.born.iter())
            .copied()
            .collect()
    });
    for id in ids {
        let mut slot = handle_to_f64(id);
        visitor.visit_nanbox_f64_slot(&mut slot);
    }
}

pub(crate) fn phase(phase: u32) {
    match phase {
        0 => EPOCH.with(|epoch| {
            let mut epoch = epoch.borrow_mut();
            epoch.young = std::mem::take(&mut epoch.born);
            epoch.live = Some(HashSet::new());
        }),
        1 => finish_full_trace(),
        _ => {
            // Aborted: nothing was proven dead, and young ids stay young.
            let _ = EPOCH.try_with(|epoch| {
                let mut epoch = epoch.borrow_mut();
                epoch.live = None;
                let young = std::mem::take(&mut epoch.young);
                epoch.born.extend(young);
            });
        }
    }
}

fn finish_full_trace() {
    #[cfg(test)]
    FULL_TRACES.with(|count| count.set(count.get() + 1));
    let (live, young, born) = EPOCH.with(|epoch| {
        let mut epoch = epoch.borrow_mut();
        let live = epoch.live.take().unwrap_or_default();
        let young = std::mem::take(&mut epoch.young);
        (live, young, epoch.born.clone())
    });
    // Object URLs are strong roots until revoked. Blobs have no edges, so
    // excluding them here is equivalent to marking them.
    let object_urls = crate::fetch_blob::object_url_blob_ids();
    let (dead, survivors, proven) = OWNED.with(|owned| {
        let mut owned = owned.borrow_mut();
        debug_assert!(
            young
                .iter()
                .all(|id| live.contains(id) || !owned.contains(id)),
            "the Fetch scanner must have observed every young id"
        );
        let keep = |id: &usize| {
            live.contains(id) || young.contains(id) || born.contains(id) || object_urls.contains(id)
        };
        let dead: Vec<_> = owned.iter().copied().filter(|id| !keep(id)).collect();
        owned.retain(|id| keep(id));
        let proven = owned
            .iter()
            .filter(|id| !young.contains(id) && !born.contains(id))
            .count();
        (dead, owned.len(), proven)
    });
    EPOCH.with(|epoch| {
        epoch.borrow_mut().trigger_at = survivors.saturating_add(MIN_TRIGGER.max(proven));
    });
    release(&dead);
}

/// Remove dead records and recycle their ids. Dropping a FormData record
/// drops its bound-method cache with it. Allocates nothing on the GC
/// heap and takes each table's lock on its own.
fn release(dead: &[usize]) {
    if dead.is_empty() {
        return;
    }
    {
        let mut table = FETCH_RESPONSES.lock().unwrap();
        for id in dead {
            table.remove(id);
        }
    }
    {
        let mut table = REQUEST_REGISTRY.lock().unwrap();
        for id in dead {
            table.remove(id);
        }
    }
    {
        let mut table = BLOB_REGISTRY.lock().unwrap();
        for id in dead {
            table.remove(id);
        }
    }
    {
        let mut table = body_metadata::FORM_DATA_REGISTRY.lock().unwrap();
        for id in dead {
            table.remove(id);
        }
    }
    FREE_FETCH_HANDLE_IDS
        .lock()
        .unwrap()
        .extend_from_slice(dead);
}

// Thread exit is also an ownership boundary. No JS value can legally refer
// into another mutator's heap; teardown must not leave its native records or
// cached pointers in process-global tables. Blobs an unrevoked object URL
// still names are kept (the URL is process-wide); they are no longer owned by
// any mutator, so they stay until process exit. This Drop uses no other TLS.
#[derive(Default)]
struct OwnedHandles(HashSet<usize>);
impl std::ops::Deref for OwnedHandles {
    type Target = HashSet<usize>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for OwnedHandles {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl Drop for OwnedHandles {
    fn drop(&mut self) {
        let object_urls = crate::fetch_blob::object_url_blob_ids();
        let dead: Vec<_> = self
            .0
            .iter()
            .copied()
            .filter(|id| !object_urls.contains(id))
            .collect();
        // Object URLs keep native Blob bytes after this mutator exits;
        // their JavaScript bags belong to the retiring heap.
        if let Ok(mut blobs) = BLOB_REGISTRY.lock() {
            for id in self.0.iter().filter(|id| object_urls.contains(id)) {
                if let Some(blob) = blobs.get_mut(id) {
                    blob.props = 0;
                }
            }
        }
        release(&dead);
    }
}

pub(crate) fn observe(bits: u64, mark: Mark, ctx: *mut c_void) -> bool {
    let id = if matches!(bits >> 48, 0xfff9 | 0x7ffd) {
        (bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else if bits >> 48 == 0 {
        // Typed native-pointer slots can contain the unboxed integer id.
        bits as usize
    } else {
        return false;
    };
    if !(FETCH_HANDLE_ID_START..FETCH_HANDLE_ID_END).contains(&id) || !owns(id) {
        return false;
    }
    let first = EPOCH.with(|epoch| {
        epoch
            .borrow_mut()
            .live
            .as_mut()
            .is_some_and(|live| live.insert(id))
    });
    if !first {
        return true;
    }
    // Snapshot before invoking the marker: an edge can cycle back through
    // another handle, and callbacks must never re-enter a held registry lock.
    let mut edges = Vec::new();
    if let Some(props) = super::native_property_bag(id).filter(|&bits| bits != 0) {
        edges.push(props);
    }
    if let Some(response) = FETCH_RESPONSES.lock().unwrap().get(&id) {
        if response.cached_headers != 0 {
            edges.push(response.cached_headers);
        }
        // The ReadableStream body is an ordinary GC object the response
        // holds (the minor scanner visits the same two slots).
        edges.extend(response.cached_body_stream);
        edges.extend(response.body_stream);
    }
    if let Some(request) = REQUEST_REGISTRY.lock().unwrap().get(&id) {
        edges.push(request.signal.to_bits());
        edges.extend(request.body_stream);
        if request.cached_headers != 0 {
            edges.push(request.cached_headers);
        }
    }
    body_metadata::form_data_edges(id, &mut edges);
    for edge in edges {
        mark(edge, ctx);
    }
    true
}

/// The verdict of the running trace on a weak key: false exactly for the ids
/// [`finish_full_trace`] releases, so no weak entry outlives its id.
pub(crate) fn is_live(bits: u64) -> bool {
    let id = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    if !owns(id) {
        return true;
    }
    let kept = EPOCH.with(|epoch| {
        let epoch = epoch.borrow();
        let Some(live) = epoch.live.as_ref() else {
            return true;
        };
        live.contains(&id) || epoch.young.contains(&id) || epoch.born.contains(&id)
    });
    kept || crate::fetch_blob::object_url_names_blob(id)
}

/// Numeric ids do not move, so no re-read is needed after a collection.
/// Heap arguments are deliberately left to the caller's relocating scopes.
pub(super) fn pin_handles(values: &[f64]) -> perry_runtime::gc::PinnedValues {
    perry_runtime::gc::PinnedValues::new(values.iter().filter_map(|&value| {
        let id = handle_id(value);
        (FETCH_HANDLE_ID_START..FETCH_HANDLE_ID_END)
            .contains(&id)
            .then(|| handle_to_f64(id))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two full collections: the first ages every id past its young epoch,
    /// the second decides by reachability alone (see the module doc). The ids
    /// in the test's own frames do not count.
    pub(super) fn collect() {
        perry_runtime::gc::testing::collect_rooted_only(2);
    }

    #[test]
    fn full_collection_reclaims_fetch_handles_and_retains_edges() {
        let _band = crate::fetch::handle_band_test_lock();
        // The GC and its precise roots are per-thread. Keep this test's full
        // collections away from unrelated fixtures' unrooted Rust locals.
        std::thread::spawn(|| unsafe {
            perry_runtime::gc::gc_init();
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let response = js_response_new(std::ptr::null(), 201.0, std::ptr::null(), 0.0);
            let root = scope.root_nanbox_f64(response);
            let _headers = js_response_get_headers(response);
            let response_id = handle_id(response);
            let dead = handle_id(js_response_new(
                std::ptr::null(),
                202.0,
                std::ptr::null(),
                0.0,
            ));
            collect();
            assert!(FETCH_RESPONSES.lock().unwrap().contains_key(&response_id));
            assert!(!FETCH_RESPONSES.lock().unwrap().contains_key(&dead));
            // The record's Headers object is an edge of the live id: the
            // same object, its list intact.
            let headers = js_response_get_headers(root.get_nanbox_f64());
            assert!(super::headers::is_headers(headers));
            // The Headers object outlives the Response that made it.
            let headers_root = scope.root_nanbox_f64(headers);
            root.set_nanbox_f64(f64::from_bits(TAG_UNDEFINED));
            collect();
            assert!(!FETCH_RESPONSES.lock().unwrap().contains_key(&response_id));
            assert!(super::headers::is_headers(headers_root.get_nanbox_f64()));
        })
        .join()
        .unwrap();
    }

    #[test]
    fn full_collection_retains_a_live_response_body_stream() {
        let _band = crate::fetch::handle_band_test_lock();
        std::thread::spawn(|| unsafe {
            perry_runtime::gc::gc_init();
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let text = perry_runtime::js_string_from_bytes(b"hi".as_ptr(), 2);
            let response = js_response_new(text, 200.0, std::ptr::null(), 0.0);
            let root = scope.root_nanbox_f64(response);
            // The stream is held by the response record alone.
            let _ = super::super::body_clone::js_response_body(response);
            collect();
            let body = super::super::body_clone::js_response_body(root.get_nanbox_f64());
            let stream = crate::streams::RsRef::from_value(body);
            assert!(crate::streams::is_readable_stream(stream));
            assert_eq!(crate::streams::drain_readable_into_bytes(stream), b"hi");
        })
        .join()
        .unwrap();
    }

    /// An abort drops the only reference to the response of a queued scheme
    /// fetch, so the record and its body go with the next full traces, as any
    /// unreachable response's do.
    #[test]
    fn an_abort_leaves_no_response_record_behind() {
        let _band = crate::fetch::handle_band_test_lock();
        let _queue = crate::common::async_bridge::pending_queue_test_lock();
        std::thread::spawn(|| unsafe {
            crate::test_runtime::initialize();
            const FETCHES: usize = 20;
            let records = || {
                let responses = FETCH_RESPONSES.lock().unwrap();
                OWNED.with(|owned| {
                    owned
                        .borrow()
                        .iter()
                        .filter(|id| responses.contains_key(id))
                        .count()
                })
            };
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let url = format!("data:,{}", "x".repeat(4096));
            let url = scope.root_string_ptr(js_string_from_bytes(url.as_ptr(), url.len() as u32));
            use perry_runtime::event_target_hook_slots as events;
            let controller = scope.root_raw_mut_ptr(events::js_abort_controller_new());
            let signal = scope.root_raw_mut_ptr(events::js_abort_controller_signal(
                controller.get_raw_mut_ptr(),
            ));
            let address = || signal.get_raw_mut_ptr::<perry_runtime::ObjectHeader>() as i64;
            unsafe extern "C" {
                fn js_fetch_set_pending_signal(signal: f64);
            }
            let promises: perry_runtime::gc::RootedSlice = (0..FETCHES)
                .map(|_| {
                    js_fetch_set_pending_signal(perry_runtime::value::js_nanbox_pointer(address()));
                    scope.root_raw_mut_ptr(js_fetch_with_options(
                        url.get_raw_const_ptr(),
                        std::ptr::null(),
                        std::ptr::null(),
                    ))
                })
                .collect();
            collect();
            assert_eq!(records(), FETCHES, "a queued response is reachable");
            abort_bridge::js_fetch_notify_signal_aborted(address());
            crate::common::async_bridge::js_stdlib_process_pending();
            for promise in &promises {
                assert_eq!(
                    perry_runtime::promise::js_promise_state(promise.get_raw_mut_ptr()),
                    2
                );
            }
            collect();
            assert_eq!(records(), 0, "a replaced response must be released");
        })
        .join()
        .unwrap();
    }

    #[test]
    fn automatic_full_traces_recycle_more_than_the_entire_handle_band() {
        let _band = crate::fetch::handle_band_test_lock();
        std::thread::spawn(|| {
            perry_runtime::gc::gc_init();
            // An empty FormData allocates no GC payload. Registry pressure itself
            // must arm full collection and the constructor must serve it, as in a
            // compiled loop, otherwise this exhausts the band.
            for _ in 0..(FETCH_HANDLE_ID_END - FETCH_HANDLE_ID_START + 8192) {
                body_metadata::js_form_data_new();
            }
            collect();
            assert!(OWNED.with(|owned| owned.borrow().is_empty()));
        })
        .join()
        .unwrap();
    }

    #[test]
    fn collection_does_not_sweep_another_mutators_handles() {
        let _band = crate::fetch::handle_band_test_lock();
        let id = alloc_blob(BlobData::blob(Vec::new(), String::new()));
        std::thread::spawn(|| {
            perry_runtime::gc::gc_init();
            alloc_blob(BlobData::blob(Vec::new(), String::new()));
            collect();
        })
        .join()
        .unwrap();
        assert!(BLOB_REGISTRY.lock().unwrap().contains_key(&id));
    }
}

#[cfg(test)]
mod ownership_tests {
    use super::*;

    #[test]
    fn the_start_of_a_marking_cycle_names_the_files_of_a_form() {
        struct Words(Vec<u64>);
        impl gc::FetchRootVisitor for Words {
            fn visit_nanbox_f64_slot(&mut self, slot: &mut f64) {
                self.0.push(slot.to_bits());
            }
            fn visit_nanbox_u64_slot(&mut self, slot: &mut u64) {
                self.0.push(*slot);
            }
        }
        let _band = crate::fetch::handle_band_test_lock();
        std::thread::spawn(|| unsafe {
            perry_runtime::gc::gc_init();
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let form = scope.root_nanbox_f64(js_form_data_new());
            let file = scope.root_nanbox_f64(handle_to_f64(alloc_blob(BlobData {
                props: 0,
                body: vec![1, 2, 3],
                content_type: "text/plain".into(),
                file_name: Some("part.txt".into()),
                last_modified_ms: Some(0.0),
            })));
            let name = js_string_from_bytes(b"part".as_ptr(), 4);
            js_form_data_append(
                form.get_nanbox_f64(),
                f64::from_bits(JSValue::string_ptr(name).bits()),
                file.get_nanbox_f64(),
                f64::from_bits(TAG_UNDEFINED),
            );
            // Everything the end of the trace learns from the form, the start names.
            let mut edges = Vec::new();
            body_metadata::form_data_edges(handle_id(form.get_nanbox_f64()), &mut edges);
            assert!(edges.contains(&file.get_nanbox_f64().to_bits()));
            let mut start = Words(Vec::new());
            gc::scan_fetch_roots_with(&mut start, true);
            assert!(edges.iter().all(|edge| start.0.contains(edge)));
        })
        .join()
        .unwrap();
    }

    #[test]
    fn request_signal_and_form_data_files_follow_their_owners() {
        let _band = crate::fetch::handle_band_test_lock();
        std::thread::spawn(|| unsafe {
            perry_runtime::gc::gc_init();
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let snapshot = br#"{"url":"https://example.com/","method":"POST","headers":[]}"#;
            let request = js_bun_http_request_from_json(
                js_string_from_bytes(snapshot.as_ptr(), snapshot.len() as u32),
                [1, 2, 3].as_ptr(),
                3,
                body_metadata::signal_or_default(f64::from_bits(TAG_UNDEFINED)),
            );
            let request_root = scope.root_nanbox_f64(request);
            let request_id = handle_id(request);
            let signal = js_request_get_signal(request);
            let headers = js_request_get_headers(request);
            let form = js_form_data_new();
            let form_root = scope.root_nanbox_f64(form);
            let blob = handle_to_f64(alloc_blob(BlobData {
                props: 0,
                body: vec![1, 2, 3],
                content_type: "text/plain".into(),
                file_name: Some("part.txt".into()),
                last_modified_ms: Some(0.0),
            }));
            let name = js_string_from_bytes(b"part".as_ptr(), 4);
            js_form_data_append(
                form,
                f64::from_bits(JSValue::string_ptr(name).bits()),
                blob,
                f64::from_bits(TAG_UNDEFINED),
            );
            super::tests::collect();
            assert_eq!(js_request_get_signal(request).to_bits(), signal.to_bits());
            assert_eq!(js_request_get_headers(request).to_bits(), headers.to_bits());
            assert!(BLOB_REGISTRY.lock().unwrap().contains_key(&handle_id(blob)));
            // A separately retained signal does not keep the request alive.
            let _signal_root = scope.root_nanbox_f64(signal);
            request_root.set_nanbox_f64(f64::from_bits(TAG_UNDEFINED));
            form_root.set_nanbox_f64(f64::from_bits(TAG_UNDEFINED));
            super::tests::collect();
            assert!(!REQUEST_REGISTRY.lock().unwrap().contains_key(&request_id));
            assert!(!body_metadata::is_registered_form_data(handle_id(form)));
            assert!(!BLOB_REGISTRY.lock().unwrap().contains_key(&handle_id(blob)));
        })
        .join()
        .unwrap();
    }
}

#[cfg(test)]
mod root_shape_tests {
    use super::*;

    #[test]
    fn heap_container_and_raw_native_slot_keep_handles_alive() {
        let _band = crate::fetch::handle_band_test_lock();
        std::thread::spawn(|| {
            perry_runtime::gc::gc_init();
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let blob = || handle_to_f64(alloc_blob(BlobData::blob(Vec::new(), String::new())));
            let boxed = blob();
            let raw = blob();
            let raw_root = scope.root_raw_mut_ptr(handle_id(raw) as *mut u8);
            let array = scope.root_raw_mut_ptr(perry_runtime::js_array_alloc(1));
            let ptr = perry_runtime::js_array_push_f64(array.get_raw_mut_ptr(), boxed);
            array.set_raw_mut_ptr(ptr);
            super::tests::collect();
            assert!(
                BLOB_REGISTRY
                    .lock()
                    .unwrap()
                    .contains_key(&handle_id(boxed))
            );
            assert!(BLOB_REGISTRY.lock().unwrap().contains_key(&handle_id(raw)));
            array.set_raw_mut_ptr(std::ptr::null_mut::<perry_runtime::ArrayHeader>());
            raw_root.set_raw_mut_ptr(std::ptr::null_mut::<u8>());
            super::tests::collect();
            assert!(
                !BLOB_REGISTRY
                    .lock()
                    .unwrap()
                    .contains_key(&handle_id(boxed))
            );
            assert!(!BLOB_REGISTRY.lock().unwrap().contains_key(&handle_id(raw)));
        })
        .join()
        .unwrap();
    }

    #[test]
    fn minor_keeps_the_cached_headers_edge() {
        let _band = crate::fetch::handle_band_test_lock();
        std::thread::spawn(|| unsafe {
            perry_runtime::gc::gc_init();
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let response = scope.root_nanbox_f64(js_response_new(
                std::ptr::null(),
                200.0,
                std::ptr::null(),
                0.0,
            ));
            let headers = js_response_get_headers(response.get_nanbox_f64());
            super::headers::headers_payload(headers)
                .unwrap()
                .store
                .set("x-kept", "1");
            perry_runtime::gc::gc_collect_minor();
            let current = js_response_get_headers(response.get_nanbox_f64());
            let store = super::headers::headers_store_of(current).unwrap();
            assert_eq!(store.get("x-kept").as_deref(), Some("1"));
        })
        .join()
        .unwrap();
    }
}

#[cfg(test)]
#[test]
fn moving_collection_rewrites_the_cached_headers_slot() {
    let _band = crate::fetch::handle_band_test_lock();
    std::thread::spawn(|| {
        perry_runtime::gc::gc_init();
        perry_runtime::gc::testing::poison();
        perry_runtime::gc::js_gc_write_barriers_emitted(1);
        struct Restore;
        impl Drop for Restore {
            fn drop(&mut self) {
                perry_runtime::gc::js_gc_write_barriers_emitted(0);
            }
        }
        let _restore = Restore;
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let owner = scope.root_nanbox_f64(unsafe {
            js_response_new(std::ptr::null(), 200.0, std::ptr::null(), 0.0)
        });
        let before = js_response_get_headers(owner.get_nanbox_f64());
        perry_runtime::gc::testing::collect_rooted_only(1);
        let after = js_response_get_headers(owner.get_nanbox_f64());
        // Only the record names the cached Headers object: the Fetch root
        // scanner is what keeps it.
        assert!(
            perry_runtime::gc::testing::kept(after, before),
            "the cached Headers object must be reached through its record"
        );
        assert!(super::headers::is_headers(after));
    })
    .join()
    .unwrap();
}
