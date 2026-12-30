//! NET-TRANSPORT-DESIGN P0 witnesses: a turnloop transport owned by a native
//! payload, on the real driver, under real collections. Each test asserts its
//! subject ran (a listener bound, a completion dispatched, a move happened),
//! and `every_net_transport_sabotage_makes_its_witness_red` runs each one
//! against the defect it exists to catch.
use super::super::*;
use super::support::*;
use crate::native_payload::{self as np, CloseOutcome, NativePayloadFamily, OwnerLink};
use crate::turnloop_net::transport::{self, TransportCore, TransportPayload};
use crate::turnloop_net::{
    NET_ACCEPT, NET_ATTEMPT, NET_ATTEMPT_FAILED, NET_ATTEMPT_START, NET_ATTEMPT_TIMEOUT,
    NET_CLOSED, NET_CONNECT, NET_DATA, NET_EOF, NET_ERROR, NET_FLAG_LINK, NetCompletion,
};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

per_test_global! {

    static DROPS: AtomicUsize = AtomicUsize::new(0);

}

/// The family's own fields; its drop is counted.
struct Ext;
impl Drop for Ext {
    fn drop(&mut self) {
        DROPS.fetch_add(1, Ordering::SeqCst);
    }
}
type Payload = TransportPayload<Ext>;

fn install(_: &mut np::PayloadPrototype) {}
static FAMILY: NativePayloadFamily = NativePayloadFamily {
    class_id: crate::native_class_ids::CRYPTO_HASH,
    name: "TransportProbe",
    constructor_export: None,
    constructor_length: 0,
    links_owner: true,
    install_prototype: install,
};

/// An unclaimed sink slot (the id-route tests hold 3).
const ROUTE: u8 = 14;

type AttemptListener = fn(OwnerLink, &NetCompletion);

#[derive(Clone, Debug)]
struct Event {
    kind: i32,
    link: usize,
    /// `link_event_owner` as the sink saw it.
    owner: Option<u64>,
    bytes: Vec<u8>,
    rerouted: bool,
    user: u64,
    /// The pump step it arrived in.
    pump: usize,
    /// Whether the socket still had an attempt handle installed.
    attached: bool,
}

thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    /// When set, the sink installs an accepted connection into a fresh
    /// payload instead of refusing it.
    static INSTALL_ACCEPTED: Cell<bool> = const { Cell::new(false) };
    static REROUTED: Cell<bool> = const { Cell::new(false) };
    static CHILD: Cell<usize> = const { Cell::new(0) };
    static PUMPS: Cell<usize> = const { Cell::new(0) };
    /// Run inside the sink on each `NET_ATTEMPT`, as a binding's listener would.
    static ON_ATTEMPT: Cell<Option<AttemptListener>> = const { Cell::new(None) };
    /// Run inside the sink on each `NET_DATA`, as a binding's data path would.
    static ON_DATA: Cell<Option<fn(OwnerLink)>> = const { Cell::new(None) };
    /// When set, the sink queues a nextTick per `Closed` that logs [`TICK`].
    static TICK_ON_CLOSED: Cell<bool> = const { Cell::new(false) };
    /// `(trigger, victim)`: the sink closes `victim` when `trigger`'s
    /// `Closed` arrives.
    static CLOSE_ON_CLOSED: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

/// The event kind a [`TICK_ON_CLOSED`] tick logs.
const TICK: i32 = -1;

extern "C-unwind" fn log_tick(
    closure: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
) -> f64 {
    let link = crate::closure::js_closure_get_capture_f64(closure, 0) as usize;
    EVENTS.with(|events| {
        events.borrow_mut().push(Event {
            kind: TICK,
            link,
            owner: None,
            bytes: Vec::new(),
            rerouted: false,
            user: 0,
            pump: PUMPS.with(Cell::get),
            attached: false,
        })
    });
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

extern "C" fn link_sink(completion: *const NetCompletion) {
    // SAFETY: dispatch passes a live completion for the duration of the call.
    let c = unsafe { &*completion };
    assert_ne!(
        c.flags & NET_FLAG_LINK,
        0,
        "a link route marks its completions"
    );
    let link = OwnerLink(c.id as usize);
    // SAFETY: the dispatched completion's ref keeps the cell alive.
    let owner = unsafe { np::link_event_owner(link) }.map(f64::to_bits);
    if c.kind == NET_ACCEPT && INSTALL_ACCEPTED.with(Cell::get) {
        let scope = RuntimeHandleScope::new();
        let child = scope.root_nanbox_f64(fresh());
        let child_link = np::owner_link(child.get_nanbox_f64(), &FAMILY).unwrap();
        // SAFETY: the child is OPEN on this thread; the completion is ours.
        unsafe {
            transport::install_accepted(core(child.get_nanbox_f64()), child_link, completion)
                .expect("install the accepted connection");
        }
        CHILD.with(|slot| slot.set(child_link.0));
    }
    let attached = owner.is_some_and(|owner| unsafe {
        np::payload_mut::<Payload>(f64::from_bits(owner), &FAMILY).is_ok_and(|payload| {
            transport::peer_addr(&mut payload.core as *mut TransportCore, link).is_some()
        })
    });
    EVENTS.with(|events| {
        events.borrow_mut().push(Event {
            kind: c.kind,
            link: link.0,
            owner,
            bytes: if (c.kind == NET_DATA || c.kind == NET_ATTEMPT) && c.len != 0 {
                unsafe { std::slice::from_raw_parts(c.data, c.len) }.to_vec()
            } else {
                Vec::new()
            },
            rerouted: REROUTED.with(Cell::get),
            user: c.user,
            pump: PUMPS.with(Cell::get),
            attached,
        })
    });
    let (trigger, victim) = CLOSE_ON_CLOSED.with(Cell::get);
    if c.kind == NET_CLOSED && link.0 == trigger {
        CLOSE_ON_CLOSED.with(|pair| pair.set((0, 0)));
        assert!(destroy(OwnerLink(victim)));
    }
    if c.kind == NET_CLOSED && TICK_ON_CLOSED.with(Cell::get) {
        let tick = crate::closure::js_closure_alloc(crate::fn_info!(unwind log_tick, 0), 1);
        crate::closure::js_closure_set_capture_f64(tick, 0, link.0 as f64);
        crate::builtins::js_queue_next_tick(tick as i64);
    }
    if c.kind == NET_ATTEMPT
        && let Some(hook) = ON_ATTEMPT.with(Cell::get)
    {
        hook(link, c);
    }
    if c.kind == NET_DATA
        && let Some(hook) = ON_DATA.with(Cell::get)
    {
        hook(link);
    }
}

extern "C" fn alternate_sink(completion: *const NetCompletion) {
    REROUTED.with(|flag| flag.set(true));
    link_sink(completion);
    REROUTED.with(|flag| flag.set(false));
}

fn fresh() -> f64 {
    np::alloc(
        &FAMILY,
        Payload {
            core: TransportCore::new(ROUTE),
            ext: Ext,
        },
        0,
        &[],
    )
}

/// The payload's core: offset 0 of the payload (`repr(C)`, core first).
fn core(value: f64) -> *mut TransportCore {
    let payload = unsafe { np::payload_mut::<Payload>(value, &FAMILY) }.expect("an OPEN payload");
    &mut payload.core as *mut TransportCore
}

fn cell(link: OwnerLink) -> *mut crate::native_handle::NativeHandleHeader {
    link.0 as *mut crate::native_handle::NativeHandleHeader
}

fn refs(link: OwnerLink) -> u32 {
    unsafe { (*cell(link)).refs }
}

fn finalized() -> usize {
    crate::native_handle::PAYLOAD_FINALIZED.load(Ordering::SeqCst)
}

fn full() {
    let before = crate::gc::block_persist_force_mark_count();
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Manual));
    run_owed_releases();
    assert_eq!(crate::gc::block_persist_force_mark_count(), before);
}

fn count(kind: i32, link: OwnerLink) -> usize {
    EVENTS.with(|events| {
        events
            .borrow()
            .iter()
            .filter(|e| e.kind == kind && e.link == link.0)
            .count()
    })
}

fn last(kind: i32, link: OwnerLink) -> Option<Event> {
    EVENTS.with(|events| {
        events
            .borrow()
            .iter()
            .rev()
            .find(|e| e.kind == kind && e.link == link.0)
            .cloned()
    })
}

/// Run loop iterations, a poll turn and a close phase each, until `want`.
fn pump_until(want: impl Fn() -> bool) -> bool {
    poll_until(|| {
        crate::turnloop_net::close_phase();
        want()
    })
}

/// Run poll turns alone until `want`.
fn poll_until(want: impl Fn() -> bool) -> bool {
    let limit = Instant::now() + Duration::from_secs(5);
    loop {
        if want() {
            return true;
        }
        if Instant::now() >= limit {
            return false;
        }
        PUMPS.with(|pumps| pumps.set(pumps.get() + 1));
        crate::event_pump::pump_net_for_test(Duration::from_millis(5));
    }
}

/// Root scanners, counters and the loop, as the payload tests set them up.
struct Fixture;
impl Fixture {
    fn start() -> Self {
        np::reset_payload_prototypes_for_tests();
        gc_register_mutable_root_scanner(np::scan_payload_prototype_roots_mut);
        register_runtime_handle_root_scanner_for_tests();
        gc_register_named_mutable_root_scanner(
            "shape_table",
            crate::object::shapes::scan_shape_table_rekey_mut,
        );
        gc_register_named_mutable_root_scanner(
            "pinned",
            crate::gc::pin::scan_pinned_object_roots_mut,
        );
        DROPS.store(0, Ordering::SeqCst);
        EVENTS.with(|events| events.borrow_mut().clear());
        INSTALL_ACCEPTED.with(|f| f.set(false));
        CHILD.with(|c| c.set(0));
        ON_ATTEMPT.with(|hook| hook.set(None));
        ON_DATA.with(|hook| hook.set(None));
        assert!(
            crate::event_pump::install_net_loop_for_test(),
            "the host must provide a turnloop loop"
        );
        assert!(
            crate::turnloop_net::register_link_sink(ROUTE, link_sink),
            "link sink registration must succeed, or every assertion is vacuous"
        );
        Fixture
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        crate::event_pump::reset_net_loop_for_test();
        EVENTS.with(|events| events.borrow_mut().clear());
        np::reset_payload_prototypes_for_tests();
    }
}

/// Close the transport and release the payload (rule 3); the `Closed` stays
/// owed. Returns whether a `NET_CLOSED` will follow.
fn destroy(link: OwnerLink) -> bool {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(unsafe { np::link_event_owner(link) }.unwrap());
    let closed = unsafe { transport::close(core(value.get_nanbox_f64()), link) }.unwrap();
    assert_eq!(
        np::close(value.get_nanbox_f64(), &FAMILY),
        CloseOutcome::Closed
    );
    closed
}

/// N1 (runtime half) + rule 2: a payload holding a driver handle, with no JS
/// reference, survives full and moving collections until the handle's
/// terminal `Closed` is dispatched; the accept on the way reaches the same
/// owner and installs into a child that is itself kept by its handle.
#[test]
fn n1_a_handle_holding_payload_lives_until_its_closed_is_dispatched() {
    let Some(_isolated) = crate::test_support::isolated_process_guard() else {
        return;
    };
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _no_stack = ConservativeScanDisabledGuard::new();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
    let addr = unsafe {
        let c = core(value.get_nanbox_f64());
        let addr = transport::tcp_listen(c, link, "127.0.0.1:0".parse().unwrap(), 16, false, true)
            .expect("listen");
        transport::accept_start(c, link).expect("accept");
        addr
    };
    assert!(crate::turnloop_net::live_handles() >= 1);
    drop(scope);
    // Prove marking reaches the unreferenced owner through the pinned cell:
    // after a sweep, a stale-but-not-reused owner would otherwise look alive.
    let owner_addr =
        (unsafe { np::link_event_owner(link) }.unwrap().to_bits() & POINTER_MASK) as usize;
    clear_marks();
    clear_mark_seeds();
    let valid_ptrs = build_valid_pointer_set();
    mark_mutable_registered_roots(&valid_ptrs);
    drain_incremental_mark_barrier_seeds(&valid_ptrs);
    assert_ne!(
        unsafe { crate::gc::mark_state::flags(header_from_user_ptr(owner_addr as *const u8)) }
            & GC_FLAG_MARKED,
        0,
        "the pinned cell must mark its otherwise unreferenced owner"
    );
    clear_marks();
    clear_mark_seeds();
    let trace = collect_minor_trace(GcTriggerKind::MallocCount);
    assert!(trace.copying_nursery.eligible);
    full();
    full();
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        0,
        "a payload holding a driver handle must survive every collection"
    );
    assert_eq!(refs(link), 1, "the installed handle holds exactly one ref");
    let before_finalized = finalized();

    INSTALL_ACCEPTED.with(|f| f.set(true));
    let _client = std::net::TcpStream::connect(addr).expect("connect to the listener");
    assert!(
        pump_until(|| count(NET_ACCEPT, link) == 1),
        "the accept must reach the unreferenced listener"
    );
    let accept = last(NET_ACCEPT, link).unwrap();
    assert_eq!(
        accept.owner,
        unsafe { np::link_event_owner(link) }.map(f64::to_bits)
    );
    let child = OwnerLink(CHILD.with(Cell::get));
    assert_ne!(child.0, 0, "the sink installed the connection");
    assert_eq!(refs(child), 1, "the accepted handle pins its own payload");
    full();
    assert_eq!(DROPS.load(Ordering::SeqCst), 0);

    // Rule 3: close moves each handle into the driver's close, and the
    // payload is released at once; the cell stays while the Closed is owed.
    assert!(destroy(link));
    assert!(destroy(child));
    assert_eq!(DROPS.load(Ordering::SeqCst), 2, "release drops T now");
    assert_eq!(
        refs(link),
        2,
        "the owed Closed and its close-phase entry keep refs after release"
    );
    full();
    assert_eq!(finalized(), before_finalized, "no cell dies while owed");
    assert!(
        pump_until(|| count(NET_CLOSED, link) == 1 && count(NET_CLOSED, child) == 1),
        "both Closed completions must be dispatched"
    );
    assert!(last(NET_CLOSED, link).unwrap().owner.is_some());
    assert_eq!(refs(link), 0);
    assert_eq!(refs(child), 0);
    full();
    assert_eq!(
        finalized(),
        before_finalized + 2,
        "after the last terminal completion the cycles are garbage"
    );
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        2,
        "the drop ran exactly once each"
    );
}

fn listener(value: f64) -> (OwnerLink, std::net::SocketAddr) {
    let link = np::owner_link(value, &FAMILY).unwrap();
    // SAFETY: the payload is OPEN on this thread.
    let addr = unsafe {
        let c = core(value);
        let any = "127.0.0.1:0".parse().unwrap();
        let addr = transport::tcp_listen(c, link, any, 128, false, true).expect("listen");
        transport::accept_start(c, link).expect("accept");
        addr
    };
    (link, addr)
}

/// A connection whose accept fails is lost alone: the binding hears of no
/// error, and the next connection arrives.
#[cfg(unix)]
#[test]
fn a_failed_accept_leaves_the_listener_accepting() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(fresh());
    let (link, addr) = listener(value.get_nanbox_f64());
    INSTALL_ACCEPTED.with(|f| f.set(true));
    for _ in 0..20 {
        let client = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None);
        let client = client.unwrap();
        client.connect(&addr.into()).unwrap();
        client.set_linger(Some(Duration::ZERO)).unwrap();
    }
    let client = std::net::TcpStream::connect(addr).unwrap();
    let port = client.local_addr().unwrap().port();
    let arrived = || {
        let child = OwnerLink(CHILD.with(Cell::get));
        // SAFETY: a child the sink installed stays open in this test.
        child.0 != 0
            && unsafe { np::link_event_owner(child) }.is_some_and(|owner| {
                // SAFETY: as above.
                unsafe { transport::peer_addr(core(owner), child) }
                    .is_some_and(|peer| peer.port() == port)
            })
    };
    assert!(pump_until(arrived), "the last connection must arrive");
    assert_eq!(count(NET_ERROR, link), 0);
}

/// Without descriptors the waiting connections are closed, the loop does not
/// keep running, and the listener accepts again when there are some.
/// The limit is this test's alone: `panic-abort-tests` gives each a process.
#[cfg(unix)]
#[test]
fn a_listener_outlives_a_shortage_of_descriptors() {
    use std::io::Read;
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(fresh());
    let (link, addr) = listener(value.get_nanbox_f64());
    let refused = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    // SAFETY: plain libc calls on descriptors of this test's own process.
    let taken = unsafe {
        let mut limit: libc::rlimit = std::mem::zeroed();
        assert_eq!(libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit), 0);
        limit.rlim_cur = limit.rlim_cur.min(256);
        assert_eq!(libc::setrlimit(libc::RLIMIT_NOFILE, &limit), 0);
        let mut taken = Vec::new();
        loop {
            let fd = libc::dup(0);
            if fd < 0 {
                break taken;
            }
            taken.push(fd);
        }
    };
    refused.connect(&addr.into()).unwrap();
    refused
        .set_read_timeout(Some(Duration::from_millis(5)))
        .unwrap();
    let refused = std::net::TcpStream::from(refused);
    assert!(
        pump_until(|| match (&refused).read(&mut [0u8]) {
            Ok(read) => read == 0,
            Err(error) => error.kind() == std::io::ErrorKind::ConnectionReset,
        }),
        "the connection that found no descriptor must be closed"
    );
    assert_eq!(count(NET_ACCEPT, link), 0);
    // SAFETY: the descriptors dup returned above.
    taken.iter().for_each(|&fd| unsafe {
        libc::close(fd);
    });
    let _client = std::net::TcpStream::connect(addr).unwrap();
    assert!(pump_until(|| count(NET_ACCEPT, link) == 1));
    assert_eq!(count(NET_ERROR, link), 0);
}

/// The cb-net-2 blocker witness (N5): `close(); listen()` reopens the same
/// object; the first listener's `Closed`, dispatched after the reopen, is
/// delivered once as that close and leaves the new listener untouched.
#[test]
fn n5_a_stale_closed_after_reopen_leaves_the_new_listener_alone() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
    unsafe {
        let c = core(value.get_nanbox_f64());
        transport::tcp_listen(c, link, "127.0.0.1:0".parse().unwrap(), 16, false, true).unwrap();
        transport::accept_start(c, link).unwrap();
    }
    assert!(destroy(link));
    let reopened = np::attach(
        value.get_nanbox_f64(),
        &FAMILY,
        Payload {
            core: TransportCore::new(ROUTE),
            ext: Ext,
        },
        0,
    );
    assert_eq!(reopened, Ok(()));
    let addr = unsafe {
        let c = core(value.get_nanbox_f64());
        let addr = transport::tcp_listen(c, link, "127.0.0.1:0".parse().unwrap(), 16, false, true)
            .unwrap();
        transport::accept_start(c, link).unwrap();
        addr
    };
    assert_eq!(
        refs(link),
        3,
        "the owed Closed, its close-phase entry and the new handle"
    );
    let handle = unsafe { (*core(value.get_nanbox_f64())).handle() };
    assert!(handle.is_some());
    assert!(
        pump_until(|| count(NET_CLOSED, link) == 1),
        "the first listener's Closed must be dispatched"
    );
    assert_eq!(
        unsafe { (*core(value.get_nanbox_f64())).handle() },
        handle,
        "a stale Closed must not touch the reopened listener"
    );
    assert_eq!(refs(link), 1);
    let _client = std::net::TcpStream::connect(addr).unwrap();
    assert!(
        pump_until(|| count(NET_ACCEPT, link) == 1),
        "the reopened listener still accepts"
    );
    assert!(destroy(link));
    assert!(pump_until(|| count(NET_CLOSED, link) == 2));
    assert_eq!(refs(link), 0);
}

/// Runtime half of N8: the original multishot read token survives a route
/// store, and bytes already sent on that read reach the new sink in order.
#[test]
fn n8_a_route_store_keeps_the_same_multishot_read() {
    use std::io::Write;
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    assert!(crate::turnloop_net::register_link_sink(
        ROUTE + 1,
        alternate_sink
    ));
    let scope = RuntimeHandleScope::new();
    let server = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(server.get_nanbox_f64(), &FAMILY).unwrap();
    let addr = unsafe {
        let c = core(server.get_nanbox_f64());
        let addr = transport::tcp_listen(c, link, "127.0.0.1:0".parse().unwrap(), 16, false, true)
            .unwrap();
        transport::accept_start(c, link).unwrap();
        addr
    };
    INSTALL_ACCEPTED.with(|flag| flag.set(true));
    let mut peer = std::net::TcpStream::connect(addr).unwrap();
    assert!(pump_until(|| CHILD.with(Cell::get) != 0));
    let child = OwnerLink(CHILD.with(Cell::get));
    let owner = scope.root_nanbox_f64(unsafe { np::link_event_owner(child) }.unwrap());
    unsafe {
        let c = core(owner.get_nanbox_f64());
        transport::read_start(c, child).unwrap();
        let read = (*c).read_operation();
        assert!(read.is_some(), "subject must have a multishot read");
        peer.write_all(b"head+same-packet").unwrap();
        transport::set_route(c, child, ROUTE + 1).unwrap();
        assert_eq!(
            (*c).read_operation(),
            read,
            "upgrade must not replace its read"
        );
    }
    assert!(pump_until(|| EVENTS.with(|events| events
        .borrow()
        .iter()
        .filter(|e| e.link == child.0)
        .map(|e| e.bytes.len())
        .sum::<usize>()
        >= 16)));
    EVENTS.with(|events| {
        let events = events.borrow();
        let reads: Vec<_> = events
            .iter()
            .filter(|e| e.link == child.0 && e.kind == NET_DATA)
            .collect();
        assert!(
            reads.iter().all(|e| e.rerouted),
            "old read tokens dispatch through the current route"
        );
        assert_eq!(
            reads
                .iter()
                .flat_map(|e| e.bytes.iter().copied())
                .collect::<Vec<_>>(),
            b"head+same-packet"
        );
    });
    assert!(destroy(child));
    assert!(destroy(link));
    assert!(pump_until(|| refs(child) == 0 && refs(link) == 0));
}

/// N9: a cancelled resolver cannot clear the reopened socket's plan, and
/// pre-connect writes survive localhost's v6-to-v4 fallback.
#[test]
fn n9_a_stale_resolve_leaves_the_new_plan_and_backlog_alone() {
    use std::io::Read;
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let scope = RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(socket.get_nanbox_f64(), &FAMILY).unwrap();
    unsafe {
        transport::tcp_connect(core(socket.get_nanbox_f64()), link, "localhost", port, true)
            .unwrap();
    }
    assert_eq!(refs(link), 1, "the old resolver is owed before any turn");
    // Capture the pending resolve op while the state the assert above pins is
    // in force; the kernel would otherwise deliver this completion at an
    // arbitrary moment (#12994).
    let cell = link.0;
    let stale_op = unsafe { transport::pending_resolve_for_test(cell) }
        .expect("the resolving socket still owes one pending resolve op");
    assert!(
        destroy(link),
        "a resolving socket owes its Closed like a handle"
    );
    np::attach(
        socket.get_nanbox_f64(),
        &FAMILY,
        Payload {
            core: TransportCore::new(ROUTE),
            ext: Ext,
        },
        0,
    )
    .unwrap();
    unsafe {
        let c = core(socket.get_nanbox_f64());
        transport::tcp_connect(c, link, "localhost", port, true).unwrap();
        transport::write(c, link, b"pre-connect".to_vec(), 1).unwrap();
    }
    // Deliver the stale resolver's completion deterministically, while the
    // new resolver's plan is live: the late terminal completion must leave the new
    // plan and backlog untouched (#12994).
    let new_op = unsafe { transport::pending_resolve_for_test(cell) }
        .expect("the new resolver owes one pending resolve op");
    assert_ne!(new_op, stale_op, "the new plan owns a fresh resolve op");
    unsafe {
        transport::replay_resolve_for_test(
            cell,
            stale_op,
            vec![std::net::SocketAddr::from(([127, 0, 0, 1], port))],
        );
    }
    assert_eq!(
        unsafe { transport::pending_resolve_for_test(cell) },
        Some(new_op),
        "a stale resolve must leave the new plan's pending op alone"
    );
    assert_eq!(
        count(NET_CONNECT, link),
        0,
        "a stale resolve must not start a connect for the new plan"
    );
    crate::turnloop_net::close_phase();
    assert_eq!(
        count(NET_CLOSED, link),
        1,
        "the destroyed incarnation's close"
    );
    assert!(
        pump_until(|| count(NET_CONNECT, link) == 1),
        "new resolver must connect despite the old terminal completion"
    );
    // The flushed write the kernel took whole completes in a nextTick
    // (`post_whole`, bee93598cd); the poll phase of a real loop runs that
    // checkpoint after each callback, this test's bare turns do not.
    assert!(
        pump_until(|| {
            crate::promise::microtasks::js_promise_run_microtasks_checkpoint();
            count(crate::turnloop_net::NET_WROTE, link) == 1
        }),
        "pre-connect write must leave the backlog"
    );
    let (mut peer, _) = listener
        .accept()
        .expect("only the new plan reaches the v4 listener");
    // accept inherits O_NONBLOCK on Darwin; the bounded read below must wait
    // for the bytes even when the completion precedes their delivery.
    peer.set_nonblocking(false).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut bytes = [0; 11];
    peer.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"pre-connect");
    assert!(destroy(link));
    assert!(pump_until(|| refs(link) == 0));
}

/// A socket closed while its name resolves owes a `Closed`, as Node's handle
/// does: the close-callbacks phase delivers it, never a driver turn, and it
/// pins the cell until then.
#[test]
fn a_socket_closed_while_resolving_gets_its_closed_from_the_close_phase() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(socket.get_nanbox_f64(), &FAMILY).unwrap();
    unsafe {
        transport::tcp_connect(core(socket.get_nanbox_f64()), link, "localhost", 1, true).unwrap();
    }
    assert!(destroy(link), "the resolving socket's Closed is owed");
    assert!(crate::turnloop_net::close_queued());
    assert!(
        poll_until(|| refs(link) == 1),
        "the cancelled resolve's ref goes"
    );
    assert_eq!(count(NET_CLOSED, link), 0, "no driver turn delivers it");
    assert!(
        !crate::turnloop_net::loop_alive(),
        "only the queue owes work"
    );
    assert_eq!(
        crate::stdlib_pump::js_stdlib_has_active_handles(),
        1,
        "the queued Closed keeps the loop alive"
    );
    assert_eq!(
        crate::timer::js_immediate_has_pending(),
        1,
        "and keeps it from parking ahead of the check phase"
    );
    crate::turnloop_net::close_phase();
    assert_eq!(count(NET_CLOSED, link), 1);
    assert_eq!(count(NET_ERROR, link) + count(NET_CONNECT, link), 0);
    assert!(!crate::turnloop_net::close_queued());
    assert_eq!(refs(link), 0, "delivery released the queued ref");
}

fn resolving_socket(scope: &RuntimeHandleScope) -> OwnerLink {
    let socket = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(socket.get_nanbox_f64(), &FAMILY).unwrap();
    unsafe {
        transport::tcp_connect(core(socket.get_nanbox_f64()), link, "localhost", 1, true).unwrap();
    }
    link
}

/// A connect whose addresses the caller is still resolving holds its writes and
/// its `end()` for the attempt those addresses start, in order.
#[test]
fn a_pending_connect_holds_writes_and_end_until_its_addresses_arrive() {
    use std::io::Read;
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let scope = RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(socket.get_nanbox_f64(), &FAMILY).unwrap();
    let c = || core(socket.get_nanbox_f64());
    unsafe {
        assert!(
            transport::write(c(), link, b"early".to_vec(), 0).is_err(),
            "no connect has begun"
        );
        transport::tcp_connect_pending(c(), link).unwrap();
        assert!(
            transport::tcp_connect_pending(c(), link).is_err(),
            "one connect at a time"
        );
        assert_eq!(transport::write(c(), link, b"one,".to_vec(), 1).unwrap(), 4);
        assert_eq!(
            transport::write(c(), link, b"two".to_vec(), 2).unwrap(),
            7,
            "both writes wait"
        );
        transport::shutdown(c(), link, 3).unwrap();
        assert!(
            transport::write(c(), link, b"late".to_vec(), 4).is_err(),
            "nothing follows end()"
        );
    }
    assert_eq!(refs(link), 0, "the caller's lookup is no driver resource");
    assert!(!crate::turnloop_net::loop_alive());
    unsafe { transport::tcp_connect_addrs(c(), link, vec![addr], true, None).unwrap() };
    assert!(pump_until(|| {
        crate::promise::js_promise_run_microtasks();
        count(crate::turnloop_net::NET_SHUTDOWN, link) == 1
    }));
    let order: Vec<(i32, u64)> = EVENTS.with(|events| {
        let events = events.borrow();
        let ours = events.iter().filter(|e| e.link == link.0);
        ours.map(|e| (e.kind, e.user)).collect()
    });
    use crate::turnloop_net::{NET_SHUTDOWN, NET_WROTE};
    assert_eq!(
        order,
        [
            (NET_CONNECT, 0),
            (NET_WROTE, 1),
            (NET_WROTE, 2),
            (NET_SHUTDOWN, 3)
        ]
    );
    let (mut peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut received = Vec::new();
    peer.read_to_end(&mut received).unwrap();
    assert_eq!(received, b"one,two");
    assert!(destroy(link));
    assert!(pump_until(|| refs(link) == 0));
}

/// Closing it drops what it held and owes a `Closed`, as a resolving hostname
/// does.
#[test]
fn a_pending_connect_closed_early_owes_its_closed() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(socket.get_nanbox_f64(), &FAMILY).unwrap();
    let c = core(socket.get_nanbox_f64());
    unsafe {
        transport::tcp_connect_pending(c, link).unwrap();
        transport::write(c, link, b"dropped".to_vec(), 1).unwrap();
    }
    assert!(destroy(link), "the pending connect's Closed is owed");
    assert_eq!(count(NET_CLOSED, link), 0);
    crate::turnloop_net::close_phase();
    assert_eq!(count(NET_CLOSED, link), 1);
    assert_eq!(count(crate::turnloop_net::NET_WROTE, link), 0);
    assert_eq!(refs(link), 0);
}

fn closed_and_ticks() -> Vec<(i32, usize)> {
    EVENTS.with(|events| {
        events
            .borrow()
            .iter()
            .filter(|e| e.kind == NET_CLOSED || e.kind == TICK)
            .map(|e| (e.kind, e.link))
            .collect()
    })
}

/// libuv runs close callbacks newest first, and each callback's ticks run
/// before the next one.
#[test]
fn the_close_phase_delivers_newest_first_with_each_closes_ticks() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let links: Vec<_> = (0..3).map(|_| resolving_socket(&scope)).collect();
    for &link in &links {
        assert!(destroy(link));
    }
    TICK_ON_CLOSED.with(|flag| flag.set(true));
    crate::turnloop_net::close_phase();
    TICK_ON_CLOSED.with(|flag| flag.set(false));
    let expected: Vec<_> = links
        .iter()
        .rev()
        .flat_map(|link| [(NET_CLOSED, link.0), (TICK, link.0)])
        .collect();
    assert_eq!(closed_and_ticks(), expected);
    assert!(pump_until(|| links.iter().all(|&link| refs(link) == 0)));
}

/// A socket a `'close'` listener closes waits for the next close phase, as a
/// handle libuv closes from a close callback does.
#[test]
fn a_close_started_by_the_close_phase_waits_for_the_next_one() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let [first, second, victim] = [(); 3].map(|()| resolving_socket(&scope));
    assert!(destroy(first));
    assert!(destroy(second));
    CLOSE_ON_CLOSED.with(|pair| pair.set((first.0, victim.0)));
    crate::turnloop_net::close_phase();
    let closed = || {
        EVENTS.with(|events| {
            events
                .borrow()
                .iter()
                .filter(|e| e.kind == NET_CLOSED)
                .map(|e| e.link)
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(closed(), [second.0, first.0]);
    assert!(
        crate::turnloop_net::close_ready(),
        "the victim's close is owed"
    );
    crate::turnloop_net::close_phase();
    assert_eq!(closed(), [second.0, first.0, victim.0]);
    assert!(pump_until(|| [first, second, victim]
        .iter()
        .all(|&link| refs(link) == 0)));
}

/// A handle's `Closed` reaches the binding only in a close phase: a driver
/// turn marks the entry ready, and until then the entry keeps the loop alive
/// without keeping it from parking.
#[test]
fn a_handles_closed_waits_for_a_close_phase() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let scope = RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(socket.get_nanbox_f64(), &FAMILY).unwrap();
    unsafe {
        transport::tcp_connect(core(socket.get_nanbox_f64()), link, "127.0.0.1", port, true)
            .unwrap();
    }
    assert!(pump_until(|| count(NET_CONNECT, link) == 1));
    assert!(destroy(link));
    assert!(crate::turnloop_net::close_queued());
    assert!(
        !crate::turnloop_net::close_ready(),
        "nothing to deliver yet"
    );
    assert!(
        poll_until(crate::turnloop_net::close_ready),
        "a turn delivers the driver's Closed to the queue"
    );
    assert_eq!(
        count(NET_CLOSED, link),
        0,
        "the poll phase does not emit it"
    );
    crate::turnloop_net::close_phase();
    assert_eq!(count(NET_CLOSED, link), 1);
    assert!(!crate::turnloop_net::close_queued());
    assert_eq!(refs(link), 0);
}

/// The close phase's own driver turn hands back only queued `Closed`
/// completions: data read in the same turn waits for the poll phase.
#[test]
fn the_close_phase_turn_leaves_other_completions_for_the_poll_phase() {
    use std::io::Write;
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let server = scope.root_nanbox_f64(fresh());
    let listener = np::owner_link(server.get_nanbox_f64(), &FAMILY).unwrap();
    let addr = unsafe {
        let c = core(server.get_nanbox_f64());
        let addr =
            transport::tcp_listen(c, listener, "127.0.0.1:0".parse().unwrap(), 16, false, true)
                .unwrap();
        transport::accept_start(c, listener).unwrap();
        addr
    };
    INSTALL_ACCEPTED.with(|flag| flag.set(true));
    let mut peer = std::net::TcpStream::connect(addr).unwrap();
    assert!(pump_until(|| CHILD.with(Cell::get) != 0));
    let reader = OwnerLink(CHILD.with(Cell::get));
    let reader_owner = scope.root_nanbox_f64(unsafe { np::link_event_owner(reader) }.unwrap());
    unsafe { transport::read_start(core(reader_owner.get_nanbox_f64()), reader).unwrap() };
    let closing = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let socket = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(socket.get_nanbox_f64(), &FAMILY).unwrap();
    unsafe {
        let port = closing.local_addr().unwrap().port();
        transport::tcp_connect(core(socket.get_nanbox_f64()), link, "127.0.0.1", port, true)
            .unwrap();
    }
    assert!(pump_until(|| count(NET_CONNECT, link) == 1));
    peer.write_all(b"poll").unwrap();
    // Loopback delivery: the bytes are readable before the close below.
    std::thread::sleep(Duration::from_millis(20));
    assert!(destroy(link));
    let mut data_staged = false;
    for _ in 0..2000 {
        crate::turnloop_net::close_phase();
        assert_eq!(count(NET_DATA, reader), 0, "a close phase delivered data");
        data_staged |= crate::event_pump::staged_for_test(reader.0, transport::link_cell) > 0;
        if data_staged && count(NET_CLOSED, link) == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(data_staged, "a close-phase turn must have read the data");
    assert_eq!(count(NET_CLOSED, link), 1);
    assert!(
        pump_until(|| count(NET_DATA, reader) == 1),
        "the poll phase delivers it"
    );
    assert!(destroy(reader));
    assert!(destroy(listener));
    crate::turnloop_net::close_phase();
}

/// A read result of the closed handle, staged ahead of its `Closed`, retires
/// with it: the close phase still delivers the `Closed` without waiting for a
/// poll phase.
#[test]
fn a_closed_handles_staged_read_does_not_hold_its_closed_back() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let scope = RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(socket.get_nanbox_f64(), &FAMILY).unwrap();
    unsafe {
        transport::tcp_connect(core(socket.get_nanbox_f64()), link, "127.0.0.1", port, true)
            .unwrap();
    }
    assert!(pump_until(|| count(NET_CONNECT, link) == 1));
    let handle = unsafe { (*core(socket.get_nanbox_f64())).handle() }.unwrap();
    assert!(destroy(link));
    crate::event_pump::stage_for_test(transport::read_result_for_test(link, ROUTE, handle));
    for _ in 0..2000 {
        crate::turnloop_net::close_phase();
        if count(NET_CLOSED, link) == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        count(NET_CLOSED, link),
        1,
        "a retired read held the Closed for a poll phase"
    );
    assert_eq!(count(NET_DATA, link), 0);
    assert_eq!(
        crate::event_pump::staged_for_test(link.0, transport::link_cell),
        0
    );
    assert_eq!(refs(link), 0);
}

/// While a completion staged for the poll phase names a closed socket's cell,
/// the cell stays pinned: its `Closed` is never delivered ahead of it.
#[test]
fn a_closed_behind_its_sockets_staged_completion_keeps_the_cell() {
    use std::io::Write;
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let server = scope.root_nanbox_f64(fresh());
    let listener = np::owner_link(server.get_nanbox_f64(), &FAMILY).unwrap();
    let addr = unsafe {
        let c = core(server.get_nanbox_f64());
        let addr =
            transport::tcp_listen(c, listener, "127.0.0.1:0".parse().unwrap(), 16, false, true)
                .unwrap();
        transport::accept_start(c, listener).unwrap();
        addr
    };
    INSTALL_ACCEPTED.with(|flag| flag.set(true));
    let mut peer = std::net::TcpStream::connect(addr).unwrap();
    assert!(pump_until(|| CHILD.with(Cell::get) != 0));
    let reader = OwnerLink(CHILD.with(Cell::get));
    let owner = scope.root_nanbox_f64(unsafe { np::link_event_owner(reader) }.unwrap());
    unsafe { transport::read_start(core(owner.get_nanbox_f64()), reader).unwrap() };
    peer.write_all(b"before close").unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert!(destroy(reader));
    for _ in 0..100 {
        crate::turnloop_net::close_phase();
        let staged = crate::event_pump::staged_for_test(reader.0, transport::link_cell);
        assert!(
            staged == 0 || refs(reader) > 0,
            "a staged completion names a cell nothing pins"
        );
        if count(NET_CLOSED, reader) == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
        crate::event_pump::pump_net_for_test(Duration::from_millis(1));
    }
    assert!(pump_until(
        || count(NET_CLOSED, reader) == 1 && refs(reader) == 0
    ));
    assert!(destroy(listener));
    assert!(pump_until(|| refs(listener) == 0));
}

/// Agent teardown drops a queued `Closed` undelivered and releases its ref.
#[test]
fn teardown_releases_the_ref_of_a_queued_closed() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(socket.get_nanbox_f64(), &FAMILY).unwrap();
    unsafe {
        transport::tcp_connect(core(socket.get_nanbox_f64()), link, "localhost", 1, true).unwrap();
    }
    assert!(destroy(link));
    assert!(
        poll_until(|| refs(link) == 1),
        "only the queued ref is left"
    );
    crate::turnloop_net::shutdown_current_thread();
    assert!(!crate::turnloop_net::close_queued());
    assert_eq!(refs(link), 0);
    assert_eq!(count(NET_CLOSED, link), 0, "no JS runs for a dying thread");
}

/// N11: the pipe server path. `close()`, a synchronous unlink (the binding's
/// job), then `listen(samePath)`: the old `Closed` neither disturbs the new
/// listener nor its socket file.
#[cfg(unix)]
#[test]
fn n11_a_pipe_server_relistens_on_its_path_across_a_stale_closed() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let dir = std::env::temp_dir().join(format!("perry-netp0-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("n11.sock");
    let _ = std::fs::remove_file(&path);
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
    unsafe {
        let c = core(value.get_nanbox_f64());
        transport::pipe_listen(c, link, &path, 16).unwrap();
        transport::accept_start(c, link).unwrap();
    }
    assert!(destroy(link));
    std::fs::remove_file(&path).expect("the binding unlinks at close, synchronously");
    np::attach(
        value.get_nanbox_f64(),
        &FAMILY,
        Payload {
            core: TransportCore::new(ROUTE),
            ext: Ext,
        },
        0,
    )
    .unwrap();
    unsafe {
        let c = core(value.get_nanbox_f64());
        transport::pipe_listen(c, link, &path, 16).unwrap();
        transport::accept_start(c, link).unwrap();
    }
    assert!(pump_until(|| count(NET_CLOSED, link) == 1));
    assert!(
        path.exists(),
        "the old Closed must not remove the new socket"
    );
    assert!(unsafe { (*core(value.get_nanbox_f64())).handle() }.is_some());
    let _client = std::os::unix::net::UnixStream::connect(&path).expect("connect to the new path");
    assert!(pump_until(|| count(NET_ACCEPT, link) == 1));
    assert!(destroy(link));
    assert!(pump_until(|| count(NET_CLOSED, link) == 2));
    let _ = std::fs::remove_dir_all(&dir);
}

/// N7: dropping a payload never reaches the loop, from the sweep or from an
/// explicit release (the cb-net blocker's "record Drop releases listener"
/// witness becomes this guard).
#[test]
fn n7_dropping_a_transport_payload_never_reaches_the_driver() {
    let Some(_isolated) = crate::test_support::isolated_process_guard() else {
        return;
    };
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _no_stack = ConservativeScanDisabledGuard::new();
    let before = finalized();
    {
        let scope = RuntimeHandleScope::new();
        let _never_connected = scope.root_nanbox_f64(fresh());
        let released = scope.root_nanbox_f64(fresh());
        let _forbid = transport::ForbidDriver::new();
        assert_eq!(
            np::close(released.get_nanbox_f64(), &FAMILY),
            CloseOutcome::Closed
        );
    }
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
    {
        let _forbid = transport::ForbidDriver::new();
        full();
    }
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        2,
        "the sweep dropped the other"
    );
    assert_eq!(finalized(), before + 2);
}

/// N10: a moving collection between submission and completion moves the
/// owner; the token still names the cell, and the event reaches the moved
/// object (the pinned cell's owner edge is rewritten).
#[test]
fn n10_a_moved_owner_still_receives_its_events() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
    let addr = unsafe {
        let c = core(value.get_nanbox_f64());
        let addr = transport::tcp_listen(c, link, "127.0.0.1:0".parse().unwrap(), 16, false, true)
            .unwrap();
        transport::accept_start(c, link).unwrap();
        addr
    };
    let before = value.get_nanbox_f64().to_bits();
    let trace = collect_minor_trace(GcTriggerKind::MallocCount);
    assert!(trace.copying_nursery.eligible);
    let moved = value.get_nanbox_f64().to_bits();
    assert_ne!(before, moved, "the fixture must move its owner");
    let _client = std::net::TcpStream::connect(addr).unwrap();
    assert!(pump_until(|| count(NET_ACCEPT, link) == 1));
    assert_eq!(
        last(NET_ACCEPT, link).unwrap().owner,
        Some(value.get_nanbox_f64().to_bits()),
        "the event must reach the moved owner"
    );
    assert!(destroy(link));
    assert!(pump_until(|| count(NET_CLOSED, link) == 1));
}

/// N6 / L8 (runtime half): a worker agent going away with a `Closed` still
/// owed runs no JS for it and dereferences no token; its heap teardown then
/// finalizes the cell despite the ref.
#[test]
fn n6_teardown_discards_owed_completions_without_dispatch() {
    let Some(_isolated) = crate::test_support::isolated_process_guard() else {
        return;
    };
    let _guard = CopyingNurseryTestGuard::new(0);
    let before = finalized();
    let (dispatched, discarded) = std::thread::spawn(|| {
        let _fixture = Fixture::start();
        let scope = RuntimeHandleScope::new();
        let value = scope.root_nanbox_f64(fresh());
        let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
        unsafe {
            let c = core(value.get_nanbox_f64());
            transport::tcp_listen(c, link, "127.0.0.1:0".parse().unwrap(), 16, false, true)
                .unwrap();
        }
        assert!(destroy(link));
        drop(scope);
        assert_eq!(DROPS.load(Ordering::SeqCst), 1);
        // The agent's teardown sets the discard rule before its last turns.
        transport::begin_teardown_for_test();
        assert!(
            pump_until(|| transport::discarded_for_test() + count(NET_CLOSED, link) >= 1),
            "the owed Closed must arrive during teardown, or the witness is vacuous"
        );
        crate::event_pump::shutdown_agent_loop();
        (count(NET_CLOSED, link), transport::discarded_for_test())
    })
    .join()
    .unwrap();
    assert_eq!(dispatched, 0, "teardown must discard, never dispatch");
    assert!(discarded >= 1);
    assert_eq!(
        finalized(),
        before + 1,
        "the worker heap teardown finalizes the pinned cell"
    );
}

/// The ABI digest folds the opaque core block: a binding built against
/// another block size computes another digest and is refused at
/// registration (perry-ffi's `register_*_sink`). The block is tight on the
/// platforms this test runs on, so the struct and the block move together.
#[test]
fn the_net_abi_digest_folds_the_transport_core_block() {
    use crate::turnloop_net::TRANSPORT_CORE_WORDS;
    use crate::turnloop_net::abi::{js_perry_net_abi_layout, net_abi_layout};
    assert_eq!(
        js_perry_net_abi_layout(),
        net_abi_layout(TRANSPORT_CORE_WORDS)
    );
    assert_ne!(
        net_abi_layout(TRANSPORT_CORE_WORDS),
        net_abi_layout(TRANSPORT_CORE_WORDS + 1)
    );
    assert_ne!(
        net_abi_layout(TRANSPORT_CORE_WORDS),
        net_abi_layout(TRANSPORT_CORE_WORDS - 1)
    );
    let size = std::mem::size_of::<TransportCore>();
    eprintln!("TransportCore: {size} bytes, block {TRANSPORT_CORE_WORDS} words");
    #[cfg(not(windows))]
    assert_eq!(
        size.div_ceil(8),
        TRANSPORT_CORE_WORDS,
        "the reserved block must match the core exactly on this platform"
    );
    assert_eq!(std::mem::offset_of!(Payload, core), 0, "core first");
}

#[test]
fn every_net_transport_sabotage_makes_its_witness_red() {
    let exe = std::env::current_exe().unwrap();
    for (var, fault, witness) in [
        (
            "PERRY_TEST_NET_SABOTAGE",
            "skip_ref",
            "n1_a_handle_holding_payload_lives_until_its_closed_is_dispatched",
        ),
        (
            "PERRY_TEST_CALLBACK_SABOTAGE",
            "mark",
            "n1_a_handle_holding_payload_lives_until_its_closed_is_dispatched",
        ),
        (
            "PERRY_TEST_NET_SABOTAGE",
            "plan_check",
            "n9_a_stale_resolve_leaves_the_new_plan_and_backlog_alone",
        ),
        (
            "PERRY_TEST_NET_SABOTAGE",
            "route_resubmit",
            "n8_a_route_store_keeps_the_same_multishot_read",
        ),
        (
            "PERRY_TEST_NET_SABOTAGE",
            "handle_check",
            "n5_a_stale_closed_after_reopen_leaves_the_new_listener_alone",
        ),
        (
            "PERRY_TEST_NET_SABOTAGE",
            "handle_check",
            "n11_a_pipe_server_relistens_on_its_path_across_a_stale_closed",
        ),
        (
            "PERRY_TEST_NET_SABOTAGE",
            "drop_closes",
            "n7_dropping_a_transport_payload_never_reaches_the_driver",
        ),
        (
            "PERRY_TEST_CALLBACK_SABOTAGE",
            "rewrite",
            "n10_a_moved_owner_still_receives_its_events",
        ),
        (
            "PERRY_TEST_NET_SABOTAGE",
            "teardown_dispatch",
            "n6_teardown_discards_owed_completions_without_dispatch",
        ),
    ] {
        if cfg!(not(unix)) && witness.starts_with("n11") {
            continue;
        }
        let name = format!("gc::tests::net_transport::{witness}");
        let output = std::process::Command::new(&exe)
            .args(["--exact", &name, "--nocapture", "--test-threads=1"])
            .env(var, fault)
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("running 1 test"),
            "{witness} must exist"
        );
        assert!(
            !output.status.success(),
            "{var}={fault} must make {witness} RED"
        );
        eprintln!(
            "net transport sabotage {var}={fault}: {witness} RED ({})",
            output.status
        );
    }
}

/// The attempts a racing connect reported, as (kind, address).
fn attempts(link: OwnerLink) -> Vec<(u64, String)> {
    EVENTS.with(|events| {
        events
            .borrow()
            .iter()
            .filter(|e| e.kind == NET_ATTEMPT && e.link == link.0)
            .map(|e| (e.user, String::from_utf8_lossy(&e.bytes).into_owned()))
            .collect()
    })
}

/// TEST-NET-1: never routed, so an attempt there hangs or fails at once.
const BLACKHOLE: [u8; 4] = [192, 0, 2, 1];

#[test]
fn a_racing_connect_moves_past_a_stalled_attempt_and_disarms_its_timer_on_connect() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let scope = RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(socket.get_nanbox_f64(), &FAMILY).unwrap();
    let addrs = vec![
        std::net::SocketAddr::from((BLACKHOLE, port)),
        std::net::SocketAddr::from(([127, 0, 0, 1], port)),
    ];
    unsafe {
        transport::tcp_connect_addrs(
            core(socket.get_nanbox_f64()),
            link,
            addrs,
            true,
            Some(Duration::from_millis(20)),
        )
        .unwrap();
    }
    assert!(
        pump_until(|| count(NET_CONNECT, link) == 1),
        "the second address connects"
    );
    let reported = attempts(link);
    assert_eq!(reported[0], (NET_ATTEMPT_START, "192.0.2.1".into()));
    assert!(
        matches!(reported[1].0, NET_ATTEMPT_TIMEOUT | NET_ATTEMPT_FAILED),
        "the stalled attempt is abandoned: {reported:?}"
    );
    assert_eq!(reported[2], (NET_ATTEMPT_START, "127.0.0.1".into()));
    let _peer = listener.accept().unwrap();
    // The connection is the only resource left: the timer and the abandoned
    // attempt's handle are closed.
    assert!(
        pump_until(|| crate::turnloop_net::live_handles() == 1),
        "no timer or abandoned handle outlives the connect"
    );
    assert_eq!(attempts(link).len(), 3, "nothing is reported after connect");
    assert!(destroy(link));
    assert!(pump_until(|| refs(link) == 0));
    assert_eq!(crate::turnloop_net::live_handles(), 0);
}

#[test]
fn closing_during_a_racing_attempt_closes_its_timer_and_reports_nothing_after() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(socket.get_nanbox_f64(), &FAMILY).unwrap();
    let addrs = vec![
        std::net::SocketAddr::from((BLACKHOLE, 9)),
        std::net::SocketAddr::from(([192, 0, 2, 2], 9)),
    ];
    unsafe {
        transport::tcp_connect_addrs(
            core(socket.get_nanbox_f64()),
            link,
            addrs,
            true,
            Some(Duration::from_millis(200)),
        )
        .unwrap();
    }
    assert_eq!(attempts(link)[0].0, NET_ATTEMPT_START);
    // `close()` alone closes the attempt timer.
    let reported = attempts(link).len();
    destroy(link);
    assert!(
        pump_until(|| refs(link) == 0),
        "the attempt, its timer and the close release every ref"
    );
    // Past the attempt timeout: a leaked timer would have fired by now.
    let limit = Instant::now() + Duration::from_millis(300);
    while Instant::now() < limit {
        crate::event_pump::pump_net_for_test(Duration::from_millis(10));
    }
    assert_eq!(
        attempts(link).len(),
        reported,
        "nothing is reported after close"
    );
    assert_eq!(count(NET_CONNECT, link), 0);
    assert_eq!(crate::turnloop_net::live_handles(), 0);
}

/// The full event record of a racing connect's attempts.
fn attempt_events(link: OwnerLink) -> Vec<Event> {
    EVENTS.with(|events| {
        events
            .borrow()
            .iter()
            .filter(|e| e.kind == NET_ATTEMPT && e.link == link.0)
            .cloned()
            .collect()
    })
}

#[test]
fn an_abandoned_attempt_is_detached_before_it_is_reported_and_the_next_starts_at_once() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let live = listener.local_addr().unwrap();
    let refused = {
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        closed.local_addr().unwrap()
    };
    let scope = RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(socket.get_nanbox_f64(), &FAMILY).unwrap();
    unsafe {
        transport::tcp_connect_addrs(
            core(socket.get_nanbox_f64()),
            link,
            vec![std::net::SocketAddr::from((BLACKHOLE, 9)), refused, live],
            true,
            Some(Duration::from_millis(20)),
        )
        .unwrap();
    }
    assert!(pump_until(|| count(NET_CONNECT, link) == 1));
    let events = attempt_events(link);
    let kinds: Vec<u64> = events.iter().map(|e| e.user).collect();
    assert_eq!(
        kinds.len(),
        5,
        "two abandoned attempts and the one that connects: {kinds:?}"
    );
    for pair in events[..4].chunks(2) {
        let (start, end) = (&pair[0], &pair[1]);
        assert_eq!(start.user, NET_ATTEMPT_START);
        assert!(
            matches!(end.user, NET_ATTEMPT_FAILED | NET_ATTEMPT_TIMEOUT),
            "{kinds:?}"
        );
        assert!(!end.attached, "a reported attempt has no handle installed");
    }
    // Each failure or timeout is followed by the next attempt in the same
    // dispatch, before the loop runs anything else.
    assert_eq!(events[1].pump, events[2].pump);
    assert_eq!(events[3].pump, events[4].pump);
    assert_eq!(events[4].user, NET_ATTEMPT_START);
    let _peer = listener.accept().unwrap();
    assert!(destroy(link));
    assert!(pump_until(|| refs(link) == 0));
    assert_eq!(crate::turnloop_net::live_handles(), 0);
}

#[test]
fn a_racing_attempt_keeps_the_loop_alive_after_the_socket_is_unrefd() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(socket.get_nanbox_f64(), &FAMILY).unwrap();
    unsafe {
        let c = core(socket.get_nanbox_f64());
        transport::tcp_connect_addrs(
            c,
            link,
            vec![
                std::net::SocketAddr::from((BLACKHOLE, 9)),
                std::net::SocketAddr::from(([192, 0, 2, 2], 9)),
            ],
            true,
            Some(Duration::from_millis(200)),
        )
        .unwrap();
        transport::set_ref(c, link, false).unwrap();
    }
    assert!(
        crate::turnloop_net::loop_alive(),
        "Node's attempt timer is ref'd, so an unref'd racing socket keeps the loop"
    );
    destroy(link);
    assert!(pump_until(|| refs(link) == 0));
    assert_eq!(crate::turnloop_net::live_handles(), 0);
}

/// libuv's `readStop`: a stopped read no longer holds the loop or takes the
/// peer's bytes; a restart reads them, and the stopped read's last
/// completion leaves a restart issued before it arrived alone.
#[test]
fn a_stopped_read_releases_the_loop_and_a_restart_reads_again() {
    use std::io::Write;
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let server = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(server.get_nanbox_f64(), &FAMILY).unwrap();
    let addr = unsafe {
        let c = core(server.get_nanbox_f64());
        let addr = transport::tcp_listen(c, link, "127.0.0.1:0".parse().unwrap(), 16, false, true)
            .unwrap();
        transport::accept_start(c, link).unwrap();
        addr
    };
    INSTALL_ACCEPTED.with(|flag| flag.set(true));
    let mut peer = std::net::TcpStream::connect(addr).unwrap();
    assert!(pump_until(|| CHILD.with(Cell::get) != 0));
    let child = OwnerLink(CHILD.with(Cell::get));
    let owner = scope.root_nanbox_f64(unsafe { np::link_event_owner(child) }.unwrap());
    let c = || core(owner.get_nanbox_f64());
    let received = || {
        EVENTS.with(|events| {
            events
                .borrow()
                .iter()
                .filter(|e| e.link == child.0 && e.kind == NET_DATA)
                .flat_map(|e| e.bytes.iter().copied())
                .collect::<Vec<_>>()
        })
    };
    unsafe {
        transport::set_ref(core(server.get_nanbox_f64()), link, false).unwrap();
        transport::read_start(c(), child).unwrap();
        assert!(
            crate::turnloop_net::loop_alive(),
            "a reading socket holds the loop"
        );
        transport::read_stop(c(), child).unwrap();
        assert_eq!((*c()).read_operation(), None);
    }
    assert!(
        pump_until(|| !crate::turnloop_net::loop_alive()),
        "a stopped socket that owes nothing releases the loop"
    );
    peer.write_all(b"held").unwrap();
    let deadline = Instant::now() + Duration::from_millis(50);
    poll_until(|| Instant::now() >= deadline);
    assert!(received().is_empty(), "a stopped read takes no bytes");

    unsafe { transport::read_start(c(), child).unwrap() };
    assert!(
        crate::turnloop_net::loop_alive(),
        "a restarted read holds the loop again"
    );
    assert!(pump_until(|| received() == b"held"));

    let restarted = unsafe {
        transport::read_stop(c(), child).unwrap();
        transport::read_start(c(), child).unwrap();
        (*c()).read_operation()
    };
    assert!(restarted.is_some());
    let deadline = Instant::now() + Duration::from_millis(50);
    pump_until(|| Instant::now() >= deadline);
    assert_eq!(
        unsafe { (*c()).read_operation() },
        restarted,
        "the stopped read's completion must not clear its restart"
    );
    peer.write_all(b"+again").unwrap();
    assert!(pump_until(|| received() == b"held+again"));
    assert!(destroy(child));
    assert!(destroy(link));
    assert!(pump_until(|| refs(child) == 0 && refs(link) == 0));
}

/// An accepted connection whose peer sent `bytes` and then its FIN before the
/// child started reading, so one poll reads both.
fn accepted_after_fin(
    scope: &RuntimeHandleScope,
    bytes: &[u8],
) -> (OwnerLink, OwnerLink, std::net::TcpStream) {
    use std::io::Write;
    let server = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(server.get_nanbox_f64(), &FAMILY).unwrap();
    let addr = unsafe {
        let c = core(server.get_nanbox_f64());
        let addr = transport::tcp_listen(c, link, "127.0.0.1:0".parse().unwrap(), 16, false, true)
            .unwrap();
        transport::accept_start(c, link).unwrap();
        addr
    };
    INSTALL_ACCEPTED.with(|flag| flag.set(true));
    let mut peer = std::net::TcpStream::connect(addr).unwrap();
    peer.write_all(bytes).unwrap();
    peer.shutdown(std::net::Shutdown::Write).unwrap();
    assert!(pump_until(|| CHILD.with(Cell::get) != 0));
    (link, OwnerLink(CHILD.with(Cell::get)), peer)
}

/// [`pump_until`] with a check phase per iteration, which delivers an EOF
/// parked behind data.
fn pump_phases_until(want: impl Fn() -> bool) -> bool {
    pump_until(|| {
        crate::turnloop_net::check_phase_begin();
        crate::turnloop_net::check_phase_end();
        while crate::turnloop_net::deliver_due_eof() {}
        want()
    })
}

fn child_core(child: OwnerLink) -> *mut TransportCore {
    core(unsafe { np::link_event_owner(child) }.unwrap())
}

/// After an EOF ended the read there is nothing to stop, and nothing to
/// restart: the socket reads no second EOF.
#[test]
fn an_ended_read_neither_stops_nor_restarts() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let (link, child, _peer) = accepted_after_fin(&scope, b"x");
    unsafe { transport::read_start(child_core(child), child).unwrap() };
    assert!(pump_phases_until(|| count(NET_EOF, child) == 1));
    unsafe {
        assert!(
            transport::read_stop(child_core(child), child).is_err(),
            "an ended read has nothing to stop"
        );
        transport::read_start(child_core(child), child).unwrap();
        assert_eq!((*child_core(child)).read_operation(), None);
    }
    let deadline = Instant::now() + Duration::from_millis(50);
    pump_phases_until(|| Instant::now() >= deadline);
    assert_eq!(count(NET_EOF, child), 1);
    assert!(destroy(child));
    assert!(destroy(link));
    assert!(pump_until(|| refs(child) == 0 && refs(link) == 0));
}

/// A read stopped and restarted from its own data completion, with its EOF
/// already read behind that data: the stopped read's EOF ends the socket and
/// cancels the restart, so no second EOF follows.
#[test]
fn a_stopped_reads_eof_cancels_the_restart_behind_it() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let (link, child, _peer) = accepted_after_fin(&scope, b"x");
    ON_DATA.with(|hook| {
        hook.set(Some(|link| unsafe {
            ON_DATA.with(|hook| hook.set(None));
            transport::read_stop(child_core(link), link).unwrap();
            transport::read_start(child_core(link), link).unwrap();
            assert!((*child_core(link)).read_operation().is_some());
        }))
    });
    unsafe { transport::read_start(child_core(child), child).unwrap() };
    assert!(pump_phases_until(|| count(NET_EOF, child) == 1));
    let deadline = Instant::now() + Duration::from_millis(50);
    pump_phases_until(|| Instant::now() >= deadline);
    assert_eq!(count(NET_DATA, child), 1, "the hook ran");
    assert_eq!(count(NET_EOF, child), 1, "the restart reads no second EOF");
    assert_eq!(unsafe { (*child_core(child)).read_operation() }, None);
    assert!(destroy(child));
    assert!(destroy(link));
    assert!(pump_until(|| refs(child) == 0 && refs(link) == 0));
}

/// While an EOF read behind data waits for its check phase, the socket starts
/// no read that could read that FIN a second time.
#[test]
fn a_parked_eof_refuses_a_new_read() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let (link, child, _peer) = accepted_after_fin(&scope, b"x");
    unsafe { transport::read_start(child_core(child), child).unwrap() };
    assert!(pump_until(|| count(NET_DATA, child) == 1));
    assert!(pump_until(|| unsafe {
        (*child_core(child)).read_operation()
    }
    .is_none()));
    assert_eq!(
        count(NET_EOF, child),
        0,
        "the EOF behind the data is parked"
    );
    unsafe {
        transport::read_start(child_core(child), child).unwrap();
        assert_eq!((*child_core(child)).read_operation(), None);
    }
    assert!(pump_phases_until(|| count(NET_EOF, child) == 1));
    let deadline = Instant::now() + Duration::from_millis(50);
    pump_phases_until(|| Instant::now() >= deadline);
    assert_eq!(count(NET_EOF, child), 1);
    assert!(destroy(child));
    assert!(destroy(link));
    assert!(pump_until(|| refs(child) == 0 && refs(link) == 0));
}

/// A write the kernel took whole on a stopped socket owes its completion,
/// then lets the loop go.
#[test]
fn a_stopped_sockets_whole_write_releases_the_loop_once_reported() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let (link, child, _peer) = accepted_after_fin(&scope, b"");
    unsafe {
        transport::set_ref(core(np::link_event_owner(link).unwrap()), link, false).unwrap();
        transport::read_start(child_core(child), child).unwrap();
        transport::read_stop(child_core(child), child).unwrap();
    }
    assert!(pump_until(|| !crate::turnloop_net::loop_alive()));
    unsafe { transport::write(child_core(child), child, b"answer".to_vec(), 7).unwrap() };
    assert!(
        crate::turnloop_net::loop_alive(),
        "an owed write holds the loop"
    );
    // The kernel took the write whole; its completion runs as a tick.
    assert!(pump_until(|| {
        crate::promise::js_promise_run_microtasks();
        count(crate::turnloop_net::NET_WROTE, child) == 1
    }));
    assert!(
        !crate::turnloop_net::loop_alive(),
        "the write's own completion lets the loop go; no later event has to"
    );
    assert!(destroy(child));
    assert!(destroy(link));
    assert!(pump_until(|| refs(child) == 0 && refs(link) == 0));
}

/// libuv's handle activity: a listener and a reading stream hold the loop,
/// an open stream that does not read holds nothing, and `unref()` gives up
/// only the reading, never an owed write.
#[test]
fn only_listening_reading_or_owed_requests_hold_the_loop() {
    use std::io::Read;
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let server = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(server.get_nanbox_f64(), &FAMILY).unwrap();
    let addr = unsafe {
        let c = core(server.get_nanbox_f64());
        transport::tcp_listen(c, link, "127.0.0.1:0".parse().unwrap(), 16, false, true).unwrap()
    };
    assert!(
        crate::turnloop_net::loop_alive(),
        "a listener holds the loop"
    );
    unsafe { transport::accept_start(core(server.get_nanbox_f64()), link).unwrap() };
    INSTALL_ACCEPTED.with(|flag| flag.set(true));
    let mut peer = std::net::TcpStream::connect(addr).unwrap();
    assert!(pump_until(|| CHILD.with(Cell::get) != 0));
    let child = OwnerLink(CHILD.with(Cell::get));
    unsafe { transport::set_ref(core(server.get_nanbox_f64()), link, false).unwrap() };
    assert!(
        pump_until(|| !crate::turnloop_net::loop_alive()),
        "an accepted stream that never reads holds nothing"
    );
    unsafe { transport::read_start(child_core(child), child).unwrap() };
    assert!(
        crate::turnloop_net::loop_alive(),
        "a reading stream holds the loop"
    );
    unsafe { transport::set_ref(child_core(child), child, false).unwrap() };
    assert!(
        !crate::turnloop_net::loop_alive(),
        "unref() gives up the reading"
    );
    let big = vec![b'w'; 16 * 1024 * 1024];
    unsafe { transport::write(child_core(child), child, big.clone(), 9).unwrap() };
    assert!(
        crate::turnloop_net::loop_alive(),
        "an owed write holds the loop whatever the handle's ref"
    );
    let reader = std::thread::spawn(move || {
        let mut sink = vec![0; big.len()];
        peer.read_exact(&mut sink).unwrap();
        peer
    });
    assert!(pump_until(|| {
        crate::promise::js_promise_run_microtasks();
        count(crate::turnloop_net::NET_WROTE, child) == 1
    }));
    assert!(pump_until(|| !crate::turnloop_net::loop_alive()));
    drop(reader.join().unwrap());
    assert!(destroy(child));
    assert!(destroy(link));
    assert!(pump_until(|| refs(child) == 0 && refs(link) == 0));
}

/// A head and a body from two places arrive as one write, in order and whole,
/// whether the kernel takes them at once or stops anywhere in between.
#[test]
fn a_head_and_its_body_arrive_as_one_write() {
    use std::io::Read;
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let (link, child, mut peer) = accepted_after_fin(&scope, b"");
    // Missing bytes fail the test instead of blocking it.
    peer.set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .unwrap();
    let pattern = |len: usize, step: usize| -> Vec<u8> {
        (0..len).map(|i| (i * step + (i >> 8)) as u8).collect()
    };
    // The last two are larger than any socket buffer: one stops in the body,
    // the other in the head.
    for (writes, (head, body)) in (1..).zip([
        (5, 0),
        (0, 5),
        (200, 81_000),
        (200, 16 << 20),
        (16 << 20, 200),
    ]) {
        let (mut head, mut body) = (pattern(head, 3), pattern(body, 7));
        let want = [&head[..], &body[..]].concat();
        let queued =
            unsafe { transport::write_two(child_core(child), child, &head, &body[..], 7).unwrap() };
        assert!(queued <= want.len());
        assert!(
            want.len() < 1 << 20 || queued > 0,
            "a socket buffer took {} bytes: this run tests no remainder",
            want.len()
        );
        // The caller's bytes are its own again as soon as the call returns.
        head.fill(b'!');
        body.fill(b'!');
        let reader = std::thread::spawn(move || {
            let mut got = vec![0; want.len()];
            peer.read_exact(&mut got).unwrap();
            assert!(got == want, "{} bytes arrived changed", want.len());
            peer
        });
        assert!(pump_until(|| {
            crate::promise::js_promise_run_microtasks();
            count(crate::turnloop_net::NET_WROTE, child) == writes
        }));
        peer = reader.join().unwrap();
    }
    assert!(destroy(child));
    assert!(destroy(link));
    assert!(pump_until(|| refs(child) == 0 && refs(link) == 0));
}

/// An EOF parked behind data owes its delivery after the check phase: the
/// process stays alive for it although no handle holds the loop any more.
#[test]
fn a_parked_eof_keeps_the_process_alive_until_delivered() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let (link, child, _peer) = accepted_after_fin(&scope, b"x");
    let active = || crate::stdlib_pump::js_stdlib_has_active_handles() != 0;
    unsafe {
        transport::set_ref(core(np::link_event_owner(link).unwrap()), link, false).unwrap();
        transport::read_start(child_core(child), child).unwrap();
    }
    assert!(pump_until(|| count(NET_DATA, child) == 1
        && unsafe { (*child_core(child)).read_operation() }.is_none()));
    assert_eq!(
        count(NET_EOF, child),
        0,
        "the EOF behind the data is parked"
    );
    assert!(
        !crate::turnloop_net::loop_alive(),
        "no handle holds the loop"
    );
    assert!(active(), "the parked EOF keeps the process alive");
    assert!(pump_phases_until(|| count(NET_EOF, child) == 1));
    assert!(!active(), "the delivered EOF owes nothing");
    assert!(destroy(child));
    assert!(destroy(link));
    assert!(pump_until(|| refs(child) == 0 && refs(link) == 0));
}

thread_local! {
    static REPLACEMENT: Cell<Option<std::net::SocketAddr>> = const { Cell::new(None) };
}

/// On the first attempt, close the socket and connect it again elsewhere, as
/// a `'connectionAttempt'` listener can.
fn reconnect_on_first_attempt(link: OwnerLink, c: &NetCompletion) {
    if c.user != NET_ATTEMPT_START || REPLACEMENT.with(Cell::get).is_none() {
        return;
    }
    let addr = REPLACEMENT.with(|slot| slot.take()).unwrap();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(unsafe { np::link_event_owner(link) }.unwrap());
    destroy(link);
    np::attach(
        value.get_nanbox_f64(),
        &FAMILY,
        Payload {
            core: TransportCore::new(ROUTE),
            ext: Ext,
        },
        0,
    )
    .unwrap();
    unsafe {
        transport::tcp_connect_addrs(core(value.get_nanbox_f64()), link, vec![addr], true, None)
            .unwrap();
    }
}

#[test]
fn a_reconnect_from_the_attempt_sink_leaves_the_old_plan_unstarted() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let live = listener.local_addr().unwrap();
    let old = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    old.set_nonblocking(true).unwrap();
    REPLACEMENT.with(|slot| slot.set(Some(live)));
    ON_ATTEMPT.with(|hook| hook.set(Some(reconnect_on_first_attempt)));
    let scope = RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(socket.get_nanbox_f64(), &FAMILY).unwrap();
    unsafe {
        transport::tcp_connect_addrs(
            core(socket.get_nanbox_f64()),
            link,
            vec![old.local_addr().unwrap(), old.local_addr().unwrap()],
            true,
            Some(Duration::from_millis(20)),
        )
        .unwrap();
    }
    assert!(
        pump_until(|| count(NET_CONNECT, link) == 1),
        "the replacement connect connects"
    );
    assert_eq!(
        attempts(link).len(),
        1,
        "the old plan never ran past its first report"
    );
    assert_eq!(
        old.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock,
        "the old plan's address was never dialed"
    );
    let _peer = loop {
        if let Ok(peer) = listener.accept() {
            break peer;
        }
        crate::event_pump::pump_net_for_test(Duration::from_millis(5));
    };
    assert!(destroy(link));
    // The close inside the sink owes a `Closed` from the close-callbacks phase.
    assert!(pump_until(|| {
        crate::turnloop_net::close_phase();
        refs(link) == 0
    }));
    assert_eq!(crate::turnloop_net::live_handles(), 0);
}

/// The write that meets a reset is reported after what the peer sent first.
#[cfg(unix)]
#[test]
fn a_failed_write_is_reported_after_what_the_peer_sent() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _fixture = Fixture::start();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let scope = RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(fresh());
    let link = np::owner_link(socket.get_nanbox_f64(), &FAMILY).unwrap();
    let c = || core(socket.get_nanbox_f64());
    unsafe {
        transport::tcp_connect_addrs(c(), link, vec![listener.local_addr().unwrap()], true, None)
            .unwrap();
    }
    assert!(pump_until(|| count(NET_CONNECT, link) == 1));
    let (peer, _) = listener.accept().unwrap();
    unsafe { transport::read_start(c(), link).unwrap() };
    crate::event_pump::pump_net_for_test(Duration::from_millis(5));
    crate::turnloop_net::tests::send_then_reset(peer, b"hello");
    unsafe { transport::write(c(), link, b"late".to_vec(), 7).unwrap() };
    assert!(pump_until(|| count(NET_ERROR, link) != 0));
    let kinds: Vec<_> = EVENTS.with(|events| {
        let events = events.borrow();
        let of_link = events.iter().filter(|e| e.link == link.0);
        of_link
            .filter(|e| e.kind == NET_DATA || e.kind == NET_ERROR)
            .map(|e| (e.kind, e.bytes.clone(), e.user))
            .collect()
    });
    assert_eq!(kinds[0], (NET_DATA, b"hello".to_vec(), 0), "{kinds:?}");
    assert!(kinds[1..].iter().any(|e| e.0 == NET_ERROR && e.2 == 7));
    assert!(destroy(link));
    assert!(pump_until(|| refs(link) == 0));
}
