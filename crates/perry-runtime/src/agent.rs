//! Agent (JS heap owner) identity for cross-thread queue dispatch. Issue #6185
//! Tier 2.
//!
//! ## The problem this solves
//!
//! Perry's cross-thread plumbing keeps three process-global queues —
//! `PENDING_THREAD_RESULTS` (`thread.rs`), `TIMER_QUEUE` / `CALLBACK_TIMERS` /
//! `INTERVAL_TIMERS` (`timer.rs`) — whose entries carry raw pointers
//! (`*mut Promise`, closure handles, argument `f64`s that may be NaN-boxed
//! pointers) into *some* thread's arena. Their drains were unconditional: any
//! thread that ran the await loop / microtask pump drained *everything*. A
//! `perry/thread` worker doing async work could therefore steal a main-thread
//! completion, deserialize it into the worker's arena, resolve a main-heap
//! promise with a worker-heap pointer, and fire main-heap timer closures on the
//! worker. When the worker exits, its arena is unmapped and the main thread
//! reads freed memory. The `unsafe impl Send` on those queue entries carried a
//! "only accessed from the pump thread" comment that nothing enforced.
//!
//! ## Why not tag with `ThreadId`
//!
//! The obvious fix — tag each entry with the `ThreadId` that enqueued it and
//! have drains skip entries they don't own — breaks Android. There, the
//! compiled TypeScript (and therefore every `setTimeout` / `setInterval` call)
//! runs on the `perry-native` thread, but the timer pump fires from the UI
//! thread via `nativePumpTick` (`perry-ui-android/src/app.rs`). A blanket
//! owner-skip would leave every Android timer un-fired forever. That's the
//! blocker that deferred the narrow slice of this fix earlier.
//!
//! ## The model: agents, and pumps that act on their behalf
//!
//! The unit that matters is not the OS thread but the **heap** — the arena the
//! queued pointers live in. We call it an *agent*.
//!
//! - The program starts with one agent, [`PRIMARY_AGENT`]. Every thread that
//!   runs user JS on the primary heap (the process main thread; Android's
//!   `perry-native` thread) belongs to it.
//! - Each `perry/thread` worker gets its **own** agent id at thread entry (see
//!   [`enter_worker_agent`]), because it gets its own arena and GC.
//! - A thread that has *not* been given an agent of its own is, by definition,
//!   not a JS heap owner: it is a **pump** running on behalf of the primary
//!   agent. Android's UI thread is exactly this. So [`current_agent`] falls back
//!   to [`PRIMARY_AGENT`] rather than inventing an id.
//!
//! That fallback is what makes the Android path keep working unchanged: the UI
//! thread resolves to `PRIMARY_AGENT`, which is precisely the agent whose timers
//! `perry-native` scheduled. Meanwhile a worker resolves to its own id, so its
//! drains can only ever touch entries it enqueued itself.
//!
//! Queue entries are tagged with [`current_agent`] at *enqueue* time and drains
//! filter on [`current_agent`] at *drain* time. Foreign entries are left in
//! place for their owner (never silently dropped mid-flight); entries belonging
//! to an agent that has exited are purged by [`retire_agent`], since that
//! agent's arena is gone and nothing can ever settle them.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

/// Identity of a JS heap (arena + GC) that queued cross-thread work.
pub type AgentId = u64;

/// The agent that owns the process's initial JS heap: the main thread, and on
/// Android the `perry-native` thread. Threads with no agent of their own (pump
/// threads such as Android's UI thread) act on this agent's behalf.
pub const PRIMARY_AGENT: AgentId = 0;

/// Source of worker agent ids. Starts at 1 — 0 is reserved for
/// [`PRIMARY_AGENT`], which is never handed out here.
static NEXT_AGENT: AtomicU64 = AtomicU64::new(1);

/// The agent this thread *owns*. [`PRIMARY_AGENT`] also means "no heap of my
/// own": the main/`perry-native` JS thread (which owns the primary heap
/// implicitly) and any pure pump thread never set it.
///
/// A `#[thread_local]` static with a symbol, not `thread_local!`: compiled code
/// of a program with thread agents asks which agent it runs on
/// (`perry-codegen/src/codegen/thread_guard.rs`). Not exported on Windows, whose
/// targets cannot export thread-locals (see `agent_ptrs.rs`).
#[cfg_attr(not(windows), unsafe(no_mangle))]
#[thread_local]
pub static PERRY_CURRENT_AGENT: Cell<AgentId> = Cell::new(PRIMARY_AGENT);

/// [`current_agent`] for compiled code that cannot name the thread-local.
#[unsafe(no_mangle)]
pub extern "C" fn perry_current_agent() -> AgentId {
    PERRY_CURRENT_AGENT.get()
}

/// Claim a fresh agent id for the calling thread. Called once at the top of
/// every `perry/thread` worker (`spawn` / `parallelMap` / `parallelFilter`),
/// before the worker can allocate or enqueue anything, so every pointer it
/// puts into a global queue is tagged as its own.
///
/// Returns the new id so the caller can hand it to [`retire_agent`] at exit.
///
/// Every agent start is also where the agent runs the program's static shape
/// seed (design step 4): once the thread reports its own agent, and before
/// any user code on it can mint a seeded literal's facts under a counter id.
pub fn enter_worker_agent() -> AgentId {
    let id = claim_identity();
    crate::object::static_shapes::js_shape_run_static_seed();
    id
}

#[inline]
fn claim_identity() -> AgentId {
    let id = NEXT_AGENT.fetch_add(1, Ordering::Relaxed);
    crate::object::method_site::note_worker_agent();
    PERRY_CURRENT_AGENT.set(id);
    id
}

#[cfg(feature = "native-host-jobs")]
mod host;
#[cfg(feature = "native-host-jobs")]
pub use host::claim_worker_agent;

/// Make the calling thread report an EXISTING agent id, without minting a new
/// one. Models the second-thread-of-one-agent shape — Android's UI thread
/// pumping on behalf of `perry-native` — which must be declined a loop of its
/// own by `event_pump::agent_loop`.
///
/// Public (and hidden) for `perry-stdlib`'s unit tests (#11472): a test that
/// owns a loop as its own agent spawns a second thread of THAT agent to
/// exercise the posting path. Programs never call it — a thread's agent is
/// fixed by [`enter_worker_agent`] or by having none.
#[doc(hidden)]
pub fn enter_agent_for_test(id: AgentId) {
    PERRY_CURRENT_AGENT.set(id);
}

/// The agent whose queued work the calling thread may touch: its own if it is a
/// worker, otherwise [`PRIMARY_AGENT`] (it is a JS thread on the primary heap,
/// or a pump acting for it).
pub fn current_agent() -> AgentId {
    PERRY_CURRENT_AGENT.get()
}

/// True when `owner` is work the calling thread is allowed to drain and run.
#[inline]
pub fn owns(owner: AgentId) -> bool {
    owner == current_agent()
}

/// Purge hooks for agent-tagged queues that live OUTSIDE this crate (#11433).
///
/// `perry-stdlib`'s promise-resolution queues (`common::async_bridge`) are
/// tagged with the enqueuing agent exactly like the timer and thread-result
/// queues below, and need the same purge when that agent dies — but they cannot
/// be named from here. A hook registers once per process and runs inside
/// [`retire_agent`] with the dying agent's id.
#[derive(Clone, Copy)]
enum RetireHook {
    Rust(fn(AgentId)),
    Ffi(extern "C" fn(AgentId)),
}
static RETIRE_HOOKS: Mutex<Vec<RetireHook>> = Mutex::new(Vec::new());

/// Register `hook` to run from [`retire_agent`]. Idempotent per function.
pub fn register_retire_hook(hook: fn(AgentId)) {
    let mut hooks = RETIRE_HOOKS.lock().unwrap_or_else(PoisonError::into_inner);
    if !hooks
        .iter()
        .any(|existing| matches!(existing, RetireHook::Rust(existing) if std::ptr::fn_addr_eq(*existing, hook)))
    {
        hooks.push(RetireHook::Rust(hook));
    }
}

/// Native bindings share the existing retire-hook list. Hooks release their
/// logical JS edges while the dying heap still exists; no JS may run here.
#[unsafe(no_mangle)]
pub extern "C" fn js_perry_agent_register_retire_hook(hook: extern "C" fn(AgentId)) {
    let mut hooks = RETIRE_HOOKS.lock().unwrap_or_else(PoisonError::into_inner);
    if !hooks.iter().any(|existing| matches!(existing, RetireHook::Ffi(existing) if std::ptr::fn_addr_eq(*existing, hook))) {
        hooks.push(RetireHook::Ffi(hook));
    }
}

/// Retire a worker agent at thread exit: its arena is about to be unmapped, so
/// any queue entry still tagged with it points at memory that is about to go
/// away. Purge those entries rather than leaving them for a drain that can
/// never legally run.
///
/// Purging is safe precisely because nothing else can own them: the entries name
/// pointers into *this* agent's arena, and no other thread may dereference them.
pub fn retire_agent(id: AgentId) {
    debug_assert_ne!(
        id, PRIMARY_AGENT,
        "the primary agent outlives the process; it is never retired"
    );
    // Finish native-addon ownership while this agent's heap and loop are
    // still live. TLS destruction cannot safely call back into the runtime.
    crate::node_api_host::hooks::shutdown_current_env();
    // turnloop P9: this agent may own a `turnloop::Loop`. Tear it down FIRST,
    // while the arena is still mapped and this thread can still run the
    // bindings' completion sinks.
    //
    // Order matters twice over. The shutdown closes every handle this agent
    // still owns and runs one nonblocking turn so their terminal completions
    // reach the binding (exactly-once release, DESIGN D4) — that is how
    // P5/P6/P7's engines learn about teardown at all, and a stranded promise
    // there presents as a hang rather than an error. And it must precede the
    // purges below: a completion delivered by that turn can legitimately
    // queue a timer or a thread result, which the purges are here to drop.
    //
    // The primary agent is not retired; its loop goes down through the
    // process-exit funnel (`event_pump::shutdown_wait_driver`) instead.
    #[cfg(not(target_arch = "wasm32"))]
    crate::event_pump::shutdown_agent_loop();
    crate::timer::purge_agent_timers(id);
    crate::thread_hook_slots::purge_agent_thread_results(id);
    // Copied out so a hook may itself take locks without holding this one.
    let hooks: Vec<RetireHook> = RETIRE_HOOKS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    for hook in hooks {
        match hook {
            RetireHook::Rust(hook) => hook(id),
            RetireHook::Ffi(hook) => hook(id),
        }
    }
    // The payloads of the worker's native handles, last: its loop and queues
    // are down, its thread-locals are not.
    crate::native_handle::release_thread_handles();
    // Deliberately do NOT clear `PERRY_CURRENT_AGENT`. Clearing it would make
    // `current_agent()` fall back to `PRIMARY_AGENT` for the rest of this
    // thread's life — i.e. a worker that has just torn down its heap would
    // start reporting itself as an owner of the *main* thread's queued work,
    // reintroducing exactly the cross-heap drain this fix removes. A retired
    // worker keeps its (now dead) id and therefore owns nothing at all.
}

/// Native thread identity for diagnostics. This identifies the physical thread,
/// separately from current_agent(), which identifies its JS heap owner.
pub fn current_thread_native_id() -> u64 {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        unsafe { libc::syscall(libc::SYS_gettid) as u64 }
    }
    #[cfg(target_vendor = "apple")]
    {
        let mut tid = 0;
        unsafe {
            libc::pthread_threadid_np(0, &mut tid);
        }
        tid
    }
    #[cfg(all(
        unix,
        not(any(target_os = "linux", target_os = "android", target_vendor = "apple"))
    ))]
    {
        unsafe { libc::pthread_self() as u64 }
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThreadId() -> u32;
        }
        unsafe { GetCurrentThreadId() as u64 }
    }
    #[cfg(not(any(unix, windows)))]
    {
        current_agent()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_retire_hooks_share_the_existing_once_per_agent_cleanup_list() {
        use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
        per_test_global! {
            static SEEN: AtomicU64 = AtomicU64::new(0);
            static CALLS: AtomicUsize = AtomicUsize::new(0);
        }
        extern "C" fn hook(agent: AgentId) {
            assert_eq!(current_agent(), agent);
            SEEN.store(agent, Ordering::SeqCst);
            CALLS.fetch_add(1, Ordering::SeqCst);
        }
        js_perry_agent_register_retire_hook(hook);
        js_perry_agent_register_retire_hook(hook);
        std::thread::spawn(|| {
            let agent = enter_worker_agent();
            retire_agent(agent);
            assert_eq!(SEEN.load(Ordering::SeqCst), agent);
            assert_eq!(CALLS.load(Ordering::SeqCst), 1);
        })
        .join()
        .unwrap();
    }

    /// A plain thread that never claims a worker agent — the main thread, or a
    /// pump like Android's UI thread — resolves to the primary agent, so it
    /// keeps draining exactly the work the primary JS thread scheduled. This is
    /// the property that keeps `nativePumpTick` delivering Android timers.
    #[test]
    fn unclaimed_threads_pump_for_the_primary_agent() {
        assert_eq!(current_agent(), PRIMARY_AGENT);
        assert!(owns(PRIMARY_AGENT));

        let pump_thread_agent = std::thread::spawn(current_agent).join().unwrap();
        assert_eq!(pump_thread_agent, PRIMARY_AGENT);
    }

    /// A worker claims its own agent, so it neither drains the primary agent's
    /// work nor collides with a sibling worker.
    #[test]
    fn workers_get_distinct_agents_and_disown_primary_work() {
        let a = std::thread::spawn(|| {
            let id = enter_worker_agent();
            assert_eq!(current_agent(), id);
            assert!(!owns(PRIMARY_AGENT), "a worker must not own primary work");
            id
        })
        .join()
        .unwrap();

        let b = std::thread::spawn(enter_worker_agent).join().unwrap();

        assert_ne!(a, PRIMARY_AGENT);
        assert_ne!(b, PRIMARY_AGENT);
        assert_ne!(a, b, "sibling workers must not share an agent");
    }
}
