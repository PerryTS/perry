//! UDP transport for the real `node:dgram` sockets (#4911), on turnloop.
//!
//! The socket is created and bound by [`crate::dgram::net`] with
//! `socket2`, because that is where Node's bind-time `SO_REUSEADDR` /
//! `SO_REUSEPORT` / `IPV6_V6ONLY` decisions live and where every post-bind
//! option setter (`addMembership`, `setMulticastInterface`, `setTTL`, …)
//! acts. A **duplicate** of the descriptor is adopted by this agent's `turnloop::Loop`, which
//! carries the receives and the sends as operations; no thread waits.
//!
//! `dup(2)` shares one open file description, so the retained `Arc<UdpSocket>`
//! names the same socket the driver is receiving on — `setsockopt` through it
//! is the same `setsockopt`, and `getsockname` answers about the same binding.
//! It is deliberately **never** read or written: turnloop sets `O_NONBLOCK` on
//! the description it adopts and the duplicate sees that too, so a blocking
//! `send_to` there would become a silent `EWOULDBLOCK`. That is why sends go through the
//! driver as well, not only receives.
//!
//! The thread path survives as a fallback for an agent with no loop (a
//! `worker_threads` agent before P3/P4, or a host where loop creation
//! failed) — the P1 coexistence rule.
//! [`uses_turnloop`] reports which path a socket actually took, so a test can
//! assert its subject ran instead of passing vacuously.
//!
//! # Ordering
//!
//! Received datagrams land on [`QUEUE`] and are drained by [`pump`] from
//! `js_run_stdlib_pump`. The producer is a completion delivered on the owning thread, so
//! the tick at which a `'message'` event fires, the AsyncLocalStorage context it restores
//! and the order of datagrams within a socket are the same on both paths.
//!
//! # Agents
//!
//! The registry and the queue are shared by every agent of the process, so each
//! socket and datagram names the agent that bound the socket. Only that agent
//! delivers its datagrams, scans its values and is kept alive by it.
//!
//! # GC
//!
//! [`scan_roots_mut`] roots the socket object and the bind-time async context,
//! and every **pending send callback**: a `send(msg, cb)`
//! whose completion has not arrived holds `cb` in [`PendingSend`], which is a
//! JS value this registry owns from submit to completion (DESIGN D3/D4). The
//! datagram bytes themselves are never JS memory — they are copied out of
//! turnloop's pooled lease inside dispatch, into the same `Vec<u8>` the thread path pushes.

use std::collections::{BTreeMap, HashMap};
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::agent::{AgentId, PRIMARY_AGENT, current_agent};
use crate::dgram::SendTarget;
use crate::turnloop_proc::{Owner, StreamEvent};

/// Poll cadence for the fallback recv loop. Only the thread path uses it.
const RECV_POLL: Duration = Duration::from_millis(250);
const RECV_CAP: usize = 65536;

/// A `send()` handed to the driver and not yet completed.
struct PendingSend {
    /// NaN-boxed completion callback — a GC root until the completion fires
    /// (see [`scan_roots_mut`]). Zero when `send()` was called without one.
    callback_bits: u64,
    context: Option<crate::async_context::AsyncContextSnapshot>,
    len: usize,
    target: SendTarget,
}

struct LiveSocket {
    owner: AgentId,
    /// NaN-boxed dgram Socket object — a GC root (see [`scan_roots_mut`]).
    socket_bits: u64,
    /// The socket as Perry keeps it. On the turnloop path this is the
    /// duplicate retained for `setsockopt`/`getsockname` only; on the fallback
    /// path it is the socket the reader thread blocks on.
    udp: Arc<UdpSocket>,
    /// Entry id in [`crate::turnloop_proc`], or `None` on the thread path.
    proc_id: Option<u64>,
    closing: Arc<AtomicBool>,
    recv_thread: Option<std::thread::JoinHandle<()>>,
    /// AsyncLocalStorage context active when the UDP handle was bound.
    context: crate::async_context::AsyncContextSnapshot,
    /// Whether this socket holds the event loop open (`ref`'d). `unref()`
    /// clears it; `ref()` sets it.
    refed: bool,
    /// In-flight sends, keyed by the token echoed back on the completion.
    sends: HashMap<u64, PendingSend>,
    next_send: u64,
}

struct Datagram {
    owner: AgentId,
    id: u64,
    data: Vec<u8>,
    src: SocketAddr,
}

static LIVE: Mutex<Option<HashMap<u64, LiveSocket>>> = Mutex::new(None);
static QUEUE: Mutex<Vec<Datagram>> = Mutex::new(Vec::new());
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
/// Number of bound + `ref`'d sockets per agent; an agent without one has no
/// entry. Taken last, after the registry's lock.
static REFED: Mutex<BTreeMap<AgentId, u64>> = Mutex::new(BTreeMap::new());
/// Number of registered sockets (any ref state) — fast path for [`pump`],
/// [`has_active`] and [`scan_roots_mut`].
static LIVE_COUNT: AtomicU64 = AtomicU64::new(0);
/// Sockets currently receiving on turnloop rather than on a thread. The
/// "subject ran" counter: a dgram assertion about turnloop is only worth
/// making if this was nonzero (DESIGN §11).
static TURNLOOP_COUNT: AtomicU64 = AtomicU64::new(0);

#[inline]
fn live_lock() -> std::sync::MutexGuard<'static, Option<HashMap<u64, LiveSocket>>> {
    LIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

#[inline]
fn queue_lock() -> std::sync::MutexGuard<'static, Vec<Datagram>> {
    QUEUE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Count one of `owner`'s sockets as holding its loop open, or no longer.
fn step_refed(owner: AgentId, refed: bool) {
    let mut counts = REFED.lock().unwrap_or_else(PoisonError::into_inner);
    if refed {
        *counts.entry(owner).or_default() += 1;
        return;
    }
    let count = counts.get(&owner).copied().unwrap_or(0);
    debug_assert!(count > 0, "dgram ref count underflow");
    if count > 1 {
        counts.insert(owner, count - 1);
    } else {
        counts.remove(&owner);
    }
}

/// Settle the counters for a socket that just left the registry.
fn uncount(ls: &LiveSocket) {
    LIVE_COUNT.fetch_sub(1, Ordering::SeqCst);
    if ls.refed {
        step_refed(ls.owner, false);
    }
    if ls.proc_id.is_some() {
        TURNLOOP_COUNT.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Register a freshly-bound socket: assign an id, adopt a duplicate of its
/// descriptor onto this agent's loop (falling back to a reader thread when
/// there is no loop), and return the id — which `dgram.rs` stashes on the JS
/// object so later method calls can recover the socket. The socket starts
/// `ref`'d.
pub(crate) fn register(socket_bits: u64, udp: Arc<UdpSocket>) -> u64 {
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    let closing = Arc::new(AtomicBool::new(false));
    let context = crate::async_context::capture_context();
    let owner = current_agent();

    let proc_id = adopt_on_loop(id, &udp);
    let recv_thread = if proc_id.is_some() {
        None
    } else {
        // No loop on this thread: keep the pre-P2 transport verbatim.
        let _ = udp.set_read_timeout(Some(RECV_POLL));
        Some(spawn_recv(owner, id, udp.clone(), closing.clone()))
    };

    // #11541: registered before the first insert (this is the only one)
    // instead of being named in `arena::thread_exit`'s dispatcher.
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        crate::arena::thread_exit::register_thread_exit_range_hook(
            release_dgram_sockets_in_freed_ranges,
        );
        crate::agent::register_retire_hook(release_retired_agent);
    });
    {
        let mut guard = live_lock();
        guard.get_or_insert_with(HashMap::new).insert(
            id,
            LiveSocket {
                owner,
                socket_bits,
                udp: udp.clone(),
                proc_id,
                closing: closing.clone(),
                recv_thread,
                context,
                refed: true,
                sends: HashMap::new(),
                next_send: 0,
            },
        );
    }
    LIVE_COUNT.fetch_add(1, Ordering::SeqCst);
    step_refed(owner, true);
    if proc_id.is_some() {
        TURNLOOP_COUNT.fetch_add(1, Ordering::SeqCst);
    }
    id
}

/// Adopt a duplicate of the bound socket onto the loop and arm its receive.
///
/// Returns `None` — meaning "use the thread" — when this agent has no loop, or
/// when duplicating or attaching failed. A failure here must not fail the
/// bind: the socket is already bound and the fallback transport is still
/// correct, just thread-backed.
fn adopt_on_loop(id: u64, udp: &UdpSocket) -> Option<u64> {
    if !crate::turnloop_proc::available() {
        return None;
    }
    #[cfg(unix)]
    let transport = {
        use std::os::fd::AsFd;
        crate::turnloop_proc::adopt::duplicate_fd(udp.as_fd()).ok()?
    };
    #[cfg(windows)]
    let transport = {
        use std::os::windows::io::AsSocket;
        crate::turnloop_proc::adopt::duplicate_socket(udp.as_socket()).ok()?
    };
    #[cfg(not(any(unix, windows)))]
    let transport = {
        let _ = udp;
        return None;
    };

    let proc_id =
        crate::turnloop_proc::adopt_stream(transport, Owner::Dgram { socket: id }).ok()?;
    if crate::turnloop_proc::recv_start(proc_id).is_err() {
        crate::turnloop_proc::close(proc_id);
        return None;
    }
    Some(proc_id)
}

fn spawn_recv(
    owner: AgentId,
    id: u64,
    udp: Arc<UdpSocket>,
    closing: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; RECV_CAP];
        loop {
            if closing.load(Ordering::Acquire) {
                break;
            }
            match udp.recv_from(&mut buf) {
                Ok((n, src)) => {
                    queue_lock().push(Datagram {
                        owner,
                        id,
                        data: buf[..n].to_vec(),
                        src,
                    });
                    if owner == PRIMARY_AGENT {
                        crate::event_pump::js_notify_main_thread();
                    } else {
                        crate::event_pump::notify_agent_work(owner);
                    }
                }
                Err(err) => match err.kind() {
                    // Read-timeout tick: loop back and recheck `closing`.
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => continue,
                    // Transient interruption — keep going.
                    std::io::ErrorKind::Interrupted => continue,
                    // Socket torn down / fatal — exit the thread.
                    _ => break,
                },
            }
        }
    })
}

/// One turnloop completion for a dgram socket, delivered on the owning thread
/// by `turnloop_proc::dispatch`.
///
/// A received datagram goes onto the same [`QUEUE`] the thread pushed to and
/// is emitted by [`pump`] on the next tick — the producer moved, the delivery
/// point did not. A completed send fires its JS callback the same way the
/// synchronous path did, through a microtask, so only *when the outcome is
/// known* changed, not how it is reported.
pub(crate) fn on_completion(id: u64, event: StreamEvent) {
    match event {
        StreamEvent::Datagram { bytes, from } => {
            // A datagram the driver had already received when `close()` ran.
            // Node delivers nothing after `'close'`.
            if live_lock()
                .as_ref()
                .and_then(|map| map.get(&id))
                .is_none_or(is_closing)
            {
                return;
            }
            queue_lock().push(Datagram {
                owner: current_agent(),
                id,
                data: bytes,
                src: from,
            });
            // The waiter's fast path is what carries this tick into `js_run_stdlib_pump`.
            crate::event_pump::js_notify_main_thread();
        }
        StreamEvent::Wrote { user, len, .. } => {
            let Some(pending) = take_send(id, user) else {
                return;
            };
            let socket_bits = match socket_bits_for(id) {
                Some(bits) => bits,
                None => return,
            };
            crate::dgram::complete_send(
                f64::from_bits(socket_bits),
                pending.callback_bits,
                Ok(pending.len.max(len)),
                pending.context,
            );
        }
        StreamEvent::Error { user, error, .. } => {
            let pending = take_send(id, user);
            let Some(socket_bits) = socket_bits_for(id) else {
                return;
            };
            let socket = f64::from_bits(socket_bits);
            match pending {
                // A failed send: report it exactly where a synchronous failure
                // was reported — the callback if there is one, otherwise an
                // `'error'` event.
                Some(pending) => crate::dgram::complete_send(
                    socket,
                    pending.callback_bits,
                    Err((error, pending.target)),
                    pending.context,
                ),
                // A receive-side failure. Node surfaces these on the socket.
                None => crate::dgram::emit_socket_error(socket, error),
            }
        }
        StreamEvent::Closed => {
            drop_entry(id);
        }
        // A dgram socket has no stream half-close and no EOF; the remaining
        // variants cannot name one.
        StreamEvent::Data(_) | StreamEvent::Eof | StreamEvent::Signal => {}
    }
}

fn take_send(id: u64, user: u64) -> Option<PendingSend> {
    if user == 0 {
        return None;
    }
    live_lock()
        .as_mut()
        .and_then(|map| map.get_mut(&id))
        .and_then(|ls| ls.sends.remove(&user))
}

fn socket_bits_for(id: u64) -> Option<u64> {
    live_lock()
        .as_ref()
        .and_then(|map| map.get(&id).map(|ls| ls.socket_bits))
}

/// Queue one datagram on the loop.
///
/// Returns [`SendRefusal::NotOnLoop`] — carrying the bytes back — when this
/// socket is thread-backed, so the caller falls through to the synchronous
/// send it used before P2. Handing the buffer back rather than reporting a
/// failure is the whole point: a thread-backed socket must still be able to
/// send, and a dropped `Vec` here would silently lose the datagram. The two
/// refusals are separate variants rather than an empty-buffer sentinel,
/// because a zero-length datagram is a real datagram Node can send.
pub(crate) fn send_on_loop(
    id: u64,
    bytes: Vec<u8>,
    dest: SocketAddr,
    target: SendTarget,
    callback_bits: u64,
) -> Result<(), SendRefusal> {
    let (proc_id, user) = {
        let mut guard = live_lock();
        let Some(ls) = guard.as_mut().and_then(|map| map.get_mut(&id)) else {
            return Err(SendRefusal::NotOnLoop(bytes, target));
        };
        let Some(proc_id) = ls.proc_id else {
            return Err(SendRefusal::NotOnLoop(bytes, target));
        };
        ls.next_send += 1;
        let user = ls.next_send;
        ls.sends.insert(
            user,
            PendingSend {
                callback_bits,
                context: (callback_bits != 0).then(crate::async_context::capture_context),
                len: bytes.len(),
                target,
            },
        );
        (proc_id, user)
    };
    // Always `send_to`, never a connected-socket `write`: Node's
    // `socket.connect()` is bookkeeping in Perry (`dgram/ops.rs` sets hidden
    // fields and never calls `connect(2)`), so the descriptor has no default
    // peer and a write would fail with EDESTADDRREQ.
    match crate::turnloop_proc::send_to(proc_id, bytes, Some(dest), user) {
        Ok(_) => Ok(()),
        Err(_) => {
            // The submission never reached the driver, so no completion will
            // name this token; release the rooted callback here rather than
            // leaking it. The bytes are gone with the refused submission, so
            // the caller is told the send failed, not asked to retry.
            let pending = take_send(id, user).expect("the send was inserted above");
            Err(SendRefusal::Refused(pending.target))
        }
    }
}

/// Why [`send_on_loop`] did not take a datagram.
pub(crate) enum SendRefusal {
    /// This socket is thread-backed; send synchronously with these bytes.
    NotOnLoop(Vec<u8>, SendTarget),
    /// The driver refused the submission and the datagram went with it.
    Refused(SendTarget),
}

/// Recover the live `UdpSocket` for `id` (set/used by `dgram.rs` methods).
///
/// On the turnloop path this is the retained duplicate: correct for
/// `setsockopt` and `getsockname`, never to be read or written (see the module
/// note on the shared `O_NONBLOCK`).
pub(crate) fn udp_for(id: u64) -> Option<Arc<UdpSocket>> {
    live_lock()
        .as_ref()
        .and_then(|map| map.get(&id).map(|ls| ls.udp.clone()))
}

/// Number of dgram sockets currently receiving on turnloop rather than on a
/// thread. The "subject ran" counter for a dgram claim, reported on the
/// `PERRY_LOOP_STATS=1` exit line.
pub fn turnloop_sockets() -> u64 {
    TURNLOOP_COUNT.load(Ordering::Relaxed)
}

/// Close + deregister a socket.
///
/// On the turnloop path the close is submitted and the registry entry survives
/// until the driver's final `Closed` completion, which is the exactly-once
/// release point (DESIGN D4) — so the retained duplicate is dropped there, in
/// [`drop_entry`], not here. On the thread path this still signals the reader
/// and joins it, as before.
pub(crate) fn unregister(id: u64) {
    let proc_id = {
        let guard = live_lock();
        guard
            .as_ref()
            .and_then(|map| map.get(&id).and_then(|ls| ls.proc_id))
    };
    if let Some(proc_id) = proc_id {
        // Stop keeping the loop alive immediately — `close()` must not hold
        // the process open for the length of its own teardown — but leave the
        // entry in place for the completion.
        //
        // Marking it closing is not bookkeeping: the entry now outlives
        // `close()` by however long the driver takes to acknowledge, and the
        // pre-P2 code relied on the entry *vanishing* here to stop delivery.
        // Without this flag a datagram queued before `close()` would reach
        // `pump` afterwards and emit `'message'` on a socket JS has already
        // seen `'close'` for.
        mark_closing(id);
        release_refcount(id);
        // Settled, not merely submitted: Node's `close()` releases the port,
        // and `node-suite/dgram/multicast/reuse-address-cleanup` binds a fresh
        // socket to it on the next statement. An asynchronous release turns
        // that into EADDRINUSE.
        crate::turnloop_proc::close_and_settle(proc_id);
        return;
    }
    let removed = {
        let mut guard = live_lock();
        guard.as_mut().and_then(|map| map.remove(&id))
    };
    if let Some(mut ls) = removed {
        ls.closing.store(true, Ordering::Release);
        wake_receiver(&ls.udp);
        if let Some(thread) = ls.recv_thread.take() {
            let _ = thread.join();
        }
        uncount(&ls);
    }
}

/// Mark a socket as closing so [`pump`] stops delivering for it, matching the
/// pre-P2 behaviour where `close()` removed the registry entry outright.
fn mark_closing(id: u64) {
    let guard = live_lock();
    if let Some(ls) = guard.as_ref().and_then(|map| map.get(&id)) {
        ls.closing.store(true, Ordering::Release);
    }
}

fn is_closing(ls: &LiveSocket) -> bool {
    ls.closing.load(Ordering::Acquire)
}

/// Stop a closing socket from holding the loop open, without removing it.
fn release_refcount(id: u64) {
    let mut guard = live_lock();
    if let Some(ls) = guard.as_mut().and_then(|map| map.get_mut(&id))
        && ls.refed
    {
        ls.refed = false;
        step_refed(ls.owner, false);
    }
}

/// Drop the registry entry after the driver's final completion. Releases the
/// retained duplicate descriptor and any send callback that will now never
/// complete.
fn drop_entry(id: u64) {
    let removed = {
        let mut guard = live_lock();
        guard.as_mut().and_then(|map| map.remove(&id))
    };
    if let Some(ls) = removed {
        uncount(&ls);
    }
}

fn wake_receiver(udp: &UdpSocket) {
    let Ok(local) = udp.local_addr() else {
        return;
    };
    let wake = if local.is_ipv4() {
        SocketAddr::from(([127, 0, 0, 1], local.port()))
    } else {
        SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], local.port()))
    };
    let _ = udp.send_to(&[], wake);
}

/// `socket.ref()` / `socket.unref()` — toggle whether this socket holds the
/// event loop open. Mirrored into turnloop's own O(1) keep-alive counter so
/// `Loop::alive()` agrees with `js_stdlib_has_active_handles` (DESIGN §8).
pub(crate) fn set_refed(id: u64, refed: bool) {
    let proc_id = {
        let mut guard = live_lock();
        let Some(ls) = guard.as_mut().and_then(|map| map.get_mut(&id)) else {
            return;
        };
        if ls.refed != refed {
            ls.refed = refed;
            step_refed(ls.owner, refed);
        }
        ls.proc_id
    };
    if let Some(proc_id) = proc_id {
        crate::turnloop_proc::set_ref(proc_id, refed);
    }
}

/// Drain this agent's queued datagrams and deliver each as a `'message'` event. Driven from
/// `js_run_stdlib_pump` every event-loop tick.
pub(crate) fn pump() {
    if LIVE_COUNT.load(Ordering::Relaxed) == 0 {
        return;
    }
    // A datagram exists on the queue only once the loop has been turned; a
    // caller that drives this pump without parking must not spin against a
    // queue nothing can fill (see `turnloop_proc::drain_pending`).
    crate::turnloop_proc::drain_pending();
    let agent = current_agent();
    let datagrams: Vec<Datagram> = queue_lock()
        .extract_if(.., |datagram| datagram.owner == agent)
        .collect();
    for datagram in datagrams {
        // The socket may have been closed between recv and pump; skip if gone.
        let live = {
            let guard = live_lock();
            guard.as_ref().and_then(|map| {
                map.get(&datagram.id)
                    .filter(|ls| !is_closing(ls))
                    .map(|ls| (ls.socket_bits, ls.context.clone()))
            })
        };
        let Some((socket_bits, context)) = live else {
            continue;
        };
        let previous = crate::async_context::enter_context(&context);
        crate::async_context::push_context_guard(
            crate::async_context::ContextGuardAction::RestoreSnapshot(previous),
        );
        crate::dgram::dgram_emit_message(socket_bits, &datagram.data, datagram.src);
        if let Some(action) = crate::async_context::pop_context_guard() {
            crate::async_context::apply_context_guard(action);
        }
    }
}

/// #11471: drop every socket registered by a thread whose arena is being
/// freed.
///
/// A [`LiveSocket`] holds the binding thread's socket object, bind-time async
/// context and pending send callbacks, and [`scan_roots_mut`] roots all of
/// them — so an entry that outlives its thread would have every later
/// collection mark (and rewrite) memory another thread's arena may already
/// have reused, [`pump`] would emit `'message'` on it, and [`REFED`]
/// would count it forever. Values never cross
/// threads, so an entry naming the dead heap anywhere is wholly the dead
/// thread's, and the whole record goes.
///
/// Runs in the exiting thread's TLS destructor (see `arena::thread_exit`):
/// no thread-locals, so the turnloop entry of a loop-backed socket is left to
/// die with that thread's loop (the retained duplicate descriptor closes when
/// the entry drops here). A thread-backed socket's reader is told to stop and
/// woken, but not joined — it exits on its own next `recv_from` return, and
/// its already-queued datagrams are skipped by [`pump`] because the entry is
/// gone. The liveness counters are decremented exactly as [`drop_entry`]
/// does, so `has_active` stays true only for sockets that still exist.
pub(crate) fn release_dgram_sockets_in_freed_ranges(
    freed: &crate::arena::thread_exit::FreedRanges,
) {
    if LIVE_COUNT.load(Ordering::Acquire) == 0 {
        return;
    }
    let removed: Vec<LiveSocket> = {
        let mut guard = live_lock();
        let Some(map) = guard.as_mut() else {
            return;
        };
        let dead: Vec<u64> = map
            .iter()
            .filter(|(_, ls)| {
                freed.holds_bits(ls.socket_bits)
                    || ls
                        .sends
                        .values()
                        .any(|pending| freed.holds_bits(pending.callback_bits))
            })
            .map(|(id, _)| *id)
            .collect();
        dead.iter().filter_map(|id| map.remove(id)).collect()
    };
    removed.into_iter().for_each(release);
}

/// Let go of a socket whose thread is ending.
fn release(mut ls: LiveSocket) {
    uncount(&ls);
    if ls.recv_thread.take().is_some() {
        ls.closing.store(true, Ordering::Release);
        wake_receiver(&ls.udp);
    }
}

/// Retire hook: the agent's loop has closed its sockets, and no other agent may
/// deliver what they had received.
fn release_retired_agent(agent: AgentId) {
    let removed: Vec<LiveSocket> = live_lock()
        .as_mut()
        .map(|map| {
            map.extract_if(|_, ls| ls.owner == agent)
                .map(|e| e.1)
                .collect()
        })
        .unwrap_or_default();
    removed.into_iter().for_each(release);
    queue_lock().retain(|datagram| datagram.owner != agent);
}

/// Test probe (#11471): is socket `id` still registered?
#[doc(hidden)]
pub fn live_socket_registered_for_test(id: u64) -> bool {
    live_lock()
        .as_ref()
        .is_some_and(|map| map.contains_key(&id))
}

/// Whether a bound + `ref`'d socket of this agent should keep its event loop alive — OR'd
/// into `js_stdlib_has_active_handles`.
pub(crate) fn has_active() -> bool {
    LIVE_COUNT.load(Ordering::Relaxed) != 0
        && REFED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(&current_agent())
}

/// GC mutable-root scanner: keep this agent's live socket objects, their bind-time
/// async contexts and in-flight send callbacks reachable across collections, and
/// rewrite the stored pointers on evacuation. Every agent visits its own.
pub(crate) fn scan_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    if LIVE_COUNT.load(Ordering::Relaxed) == 0 {
        return;
    }
    if let Some(map) = live_lock().as_mut() {
        let agent = current_agent();
        for ls in map.values_mut().filter(|ls| ls.owner == agent) {
            visitor.visit_nanbox_u64_slot(&mut ls.socket_bits);
            crate::async_context::scan_snapshot_roots_mut(&mut ls.context, visitor);
            for pending in ls.sends.values_mut() {
                if pending.callback_bits != 0 {
                    visitor.visit_nanbox_u64_slot(&mut pending.callback_bits);
                }
                if let Some(context) = pending.context.as_mut() {
                    crate::async_context::scan_snapshot_roots_mut(context, visitor);
                }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod agent_tests {
    //! Two agents with sockets in the shared registry.
    use super::*;
    use crate::agent::{enter_agent_for_test, enter_worker_agent, retire_agent};

    fn scanned(agent: AgentId) -> Vec<u64> {
        enter_agent_for_test(agent);
        let mut found = Vec::new();
        let mut record = |value: f64| found.push(value.to_bits());
        scan_roots_mut(&mut crate::gc::RuntimeRootVisitor::for_copy(&mut record));
        found.retain(|bits| (0x7FFD_0000_0000_1000..=0x7FFD_0000_0000_9000).contains(bits));
        found
    }

    /// A closing socket that has received a datagram, so delivering it runs no JS.
    fn socket(agent: AgentId, bits: u64) -> u64 {
        enter_agent_for_test(agent);
        let udp = Arc::new(UdpSocket::bind("127.0.0.1:0").unwrap());
        let src = udp.local_addr().unwrap();
        let id = register(bits, udp);
        mark_closing(id);
        queue_lock().push(Datagram {
            owner: agent,
            id,
            data: Vec::new(),
            src,
        });
        id
    }

    fn queued(id: u64) -> usize {
        queue_lock().iter().filter(|d| d.id == id).count()
    }

    #[test]
    fn each_agent_has_its_own_datagrams_roots_and_keep_alive() {
        std::thread::spawn(|| {
            let [a, b, idle] = std::array::from_fn(|_| enter_worker_agent());
            let (first, second) = (0x7FFD_0000_0000_1000, 0x7FFD_0000_0000_2000);
            let (of_a, of_b) = (socket(a, first), socket(b, second));

            assert_eq!(scanned(a), [first]);
            assert_eq!(scanned(b), [second]);
            assert!(scanned(idle).is_empty());

            enter_agent_for_test(idle);
            assert!(!has_active());
            pump();
            assert_eq!((queued(of_a), queued(of_b)), (1, 1));

            enter_agent_for_test(a);
            assert!(has_active());
            pump();
            assert_eq!((queued(of_a), queued(of_b)), (0, 1));
            set_refed(of_a, false);
            assert!(!has_active());

            retire_agent(a);
            assert!(!live_socket_registered_for_test(of_a));
            assert!(live_socket_registered_for_test(of_b));
            enter_agent_for_test(b);
            assert!(has_active());

            retire_agent(b);
            assert!(!live_socket_registered_for_test(of_b));
            assert_eq!(queued(of_b), 0);
            assert!(!has_active());
        })
        .join()
        .unwrap();
    }
}
