use super::*;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::Duration;

pub type NapiAsyncExecuteCallback = Option<unsafe extern "C" fn(NapiEnv, *mut c_void)>;
pub type NapiAsyncCompleteCallback = Option<unsafe extern "C" fn(NapiEnv, NapiStatus, *mut c_void)>;

const WORK_CREATED: u8 = 0;
const WORK_QUEUED: u8 = 1;
const WORK_RUNNING: u8 = 2;
const WORK_COMPLETING: u8 = 3;
const WORK_CANCELLED: u8 = 4;
const WORK_COMPLETE: u8 = 5;

pub(crate) struct AsyncWorkInner {
    env_address: usize,
    env_serial: u64,
    owner: std::thread::ThreadId,
    execute: usize,
    complete: NapiAsyncCompleteCallback,
    data: usize,
    module: Option<u32>,
    state: AtomicU8,
    deleted: AtomicBool,
    /// In the completion queue already. The pool hands a finished work item to
    /// its thread, and [`settle_env_async_work`] may have taken it before that.
    handed_over: AtomicBool,
}

pub(crate) struct AsyncWorkRecord {
    pub env_serial: u64,
    pub inner: Arc<AsyncWorkInner>,
}

pub(crate) type AsyncCompletionQueue = Mutex<VecDeque<Arc<AsyncWorkInner>>>;
static COMPLETIONS: LazyLock<AsyncCompletionQueue> =
    LazyLock::new(crate::native_finalizer_hook::new_completion_queue);
pub(crate) fn new_completion_queue() -> AsyncCompletionQueue {
    Mutex::new(VecDeque::new())
}
pub(super) fn install_completion_queue() {
    crate::native_finalizer_hook::set_completion_queue(new_completion_queue);
}

static ACTIVE_WORK: AtomicUsize = AtomicUsize::new(0);

/// Signalled each time an addon's `execute` has returned, for a thread that
/// waits in [`settle_env_async_work`].
static EXECUTE_RETURNED: Condvar = Condvar::new();
static EXECUTE_RETURNED_LOCK: Mutex<()> = Mutex::new(());

fn work(env: NapiEnv, handle: NapiAsyncWork) -> Option<Arc<AsyncWorkInner>> {
    if handle.is_null() {
        return None;
    }
    with_env(env, |env| {
        let index = *env.async_work_lookup.get(&(handle as usize))?;
        env.async_works
            .get(index)
            .filter(|record| record.env_serial == env.serial)
            .map(|record| Arc::clone(&record.inner))
    })
    .flatten()
}

fn enqueue_completion(work: Arc<AsyncWorkInner>) {
    if work.handed_over.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Ok(mut queue) = COMPLETIONS.lock() {
        queue.push_back(work);
    }
    crate::event_pump::js_notify_main_thread();
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_create_async_work(
    env: NapiEnv,
    async_resource: NapiValue,
    async_resource_name: NapiValue,
    execute: NapiAsyncExecuteCallback,
    complete: NapiAsyncCompleteCallback,
    data: *mut c_void,
    result: *mut NapiAsyncWork,
) -> NapiStatus {
    if result.is_null() || execute.is_none() {
        return set_status(
            env,
            NapiStatus::InvalidArg,
            "execute and result must not be null",
        );
    }
    if (!async_resource.is_null() && value_bits(env, async_resource).is_err())
        || value_bits(env, async_resource_name).is_err()
    {
        return set_status(
            env,
            NapiStatus::InvalidArg,
            "async resource handles are invalid",
        );
    }
    let env_serial = match with_env(env, |env| env.serial) {
        Some(serial) => serial,
        None => return NapiStatus::InvalidArg,
    };
    let inner = Arc::new(AsyncWorkInner {
        env_address: env as usize,
        env_serial,
        owner: std::thread::current().id(),
        execute: execute.unwrap() as usize,
        complete,
        data: data as usize,
        module: active_module(env),
        state: AtomicU8::new(WORK_CREATED),
        deleted: AtomicBool::new(false),
        handed_over: AtomicBool::new(false),
    });
    let handle = with_env_mut(env, |env| {
        let mut record = Box::new(AsyncWorkRecord {
            env_serial: env.serial,
            inner,
        });
        let pointer = (&mut *record) as *mut AsyncWorkRecord as NapiAsyncWork;
        env.async_work_lookup
            .insert(pointer as usize, env.async_works.len());
        env.async_works.push(record);
        pointer
    });
    let Some(handle) = handle else {
        return NapiStatus::InvalidArg;
    };
    *result = handle;
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_queue_async_work(
    env: NapiEnv,
    handle: NapiAsyncWork,
) -> NapiStatus {
    let Some(work) = work(env, handle) else {
        return set_status(env, NapiStatus::InvalidArg, "async work is unknown");
    };
    if work.deleted.load(Ordering::Acquire)
        || work
            .state
            .compare_exchange(
                WORK_CREATED,
                WORK_QUEUED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
    {
        return set_status(
            env,
            NapiStatus::GenericFailure,
            "async work cannot be queued",
        );
    }
    ACTIVE_WORK.fetch_add(1, Ordering::AcqRel);
    // turnloop P4: an addon's async work is exactly what the shared blocking pool is for
    // (DESIGN D8); one fresh OS thread per queued work item would pay a thread creation per
    // request, with nothing bounding how many run at once.
    //
    // `execute` is the addon's own C function and only ever touches the data
    // pointer it was given; the `complete` half, which runs JS, runs on
    // the owning thread out of `COMPLETIONS`.
    //
    // A thread with no loop spawns a dedicated OS thread rather than running the
    // addon's `execute` inline: an addon that queues async work expects it
    // *not* to run on the JS thread (that is the whole point of the API), so
    // `submit_or_run_inline` would be the wrong fallback here.
    #[cfg(not(target_arch = "wasm32"))]
    let queued = {
        let pooled = std::sync::Arc::clone(&work);
        crate::turnloop_pool::submit(
            move || run_async_work(pooled),
            |delivery| {
                if let crate::turnloop_pool::Delivery::Done(work) = delivery {
                    // On the owning thread already; push into the same queue the
                    // thread pushed into, so `drain_async_completions` and its
                    // handle-scope handling are untouched.
                    finish_async_work(work);
                }
            },
        )
        .is_ok()
    };
    #[cfg(target_arch = "wasm32")]
    let queued = false;
    if !queued {
        std::thread::spawn(move || {
            if let Some(work) = run_async_work(work) {
                finish_async_work(Some(work));
            }
        });
    }
    ok(env)
}

/// Run one queued work item's `execute` callback, wherever this is called.
///
/// Returns the record when it really ran, and `None` when the state machine
/// had already moved it out of `WORK_QUEUED` (a cancel won). The `Arc` is
/// carried through rather than captured so the same body serves the pool path
/// and the no-loop thread fallback.
fn run_async_work(work: Arc<AsyncWorkInner>) -> Option<Arc<AsyncWorkInner>> {
    if work
        .state
        .compare_exchange(
            WORK_QUEUED,
            WORK_RUNNING,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_err()
    {
        return None;
    }
    let execute: unsafe extern "C" fn(NapiEnv, *mut c_void) =
        unsafe { std::mem::transmute(work.execute) };
    unsafe {
        execute(work.env_address as NapiEnv, work.data as *mut c_void);
    }
    {
        // Under the lock, so that a waiter cannot miss it between its look at
        // the state and its wait.
        let _guard = EXECUTE_RETURNED_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        work.state.store(WORK_COMPLETING, Ordering::Release);
    }
    EXECUTE_RETURNED.notify_all();
    Some(work)
}

/// Hand a finished work item to the owning thread's completion queue.
fn finish_async_work(work: Option<Arc<AsyncWorkInner>>) {
    if let Some(work) = work {
        enqueue_completion(work);
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_cancel_async_work(
    env: NapiEnv,
    handle: NapiAsyncWork,
) -> NapiStatus {
    let Some(work) = work(env, handle) else {
        return set_status(env, NapiStatus::InvalidArg, "async work is unknown");
    };
    if work
        .state
        .compare_exchange(
            WORK_QUEUED,
            WORK_CANCELLED,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_err()
    {
        return set_status(
            env,
            NapiStatus::GenericFailure,
            "async work is not waiting in the queue",
        );
    }
    enqueue_completion(work);
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_delete_async_work(
    env: NapiEnv,
    handle: NapiAsyncWork,
) -> NapiStatus {
    let Some(work) = work(env, handle) else {
        return set_status(env, NapiStatus::InvalidArg, "async work is unknown");
    };
    if work.deleted.swap(true, Ordering::AcqRel) {
        return set_status(env, NapiStatus::InvalidArg, "async work is already deleted");
    }
    ok(env)
}

#[cfg(not(target_arch = "wasm32"))]
fn env_is_ending() -> bool {
    NODE_API_ENV.with(|cell| {
        cell.borrow()
            .as_deref()
            .is_some_and(|env| env.shutting_down)
    })
}

pub(crate) fn drain_async_completions() -> i32 {
    // turnloop P4, and the rule P2 established: a pump has to turn the loop
    // before it drains its queue. A thread-backed work item had already pushed
    // its completion by the time anything looked; a pool-backed one exists only
    // once the loop has been turned, so a caller that drives this pump without
    // parking — an addon's own poll loop, and this module's unit tests — would
    // otherwise spin against a queue nothing can fill.
    //
    // Costs a thread-local read and no syscall when this process has queued no
    // pool job.
    //
    // A thread that ends takes its finished work by itself
    // ([`settle_env_async_work`]): a turn would also run the program's listeners.
    #[cfg(not(target_arch = "wasm32"))]
    if crate::turnloop_pool::has_pending_jobs() && !env_is_ending() {
        crate::event_pump::js_loop_turn_bounded(0);
    }
    let current = std::thread::current().id();
    let ready = {
        let Ok(mut queue) = COMPLETIONS.lock() else {
            return 0;
        };
        let mut ready = Vec::new();
        let mut retained = VecDeque::new();
        while let Some(work) = queue.pop_front() {
            if work.owner == current {
                ready.push(work);
            } else {
                retained.push_back(work);
            }
        }
        *queue = retained;
        ready
    };
    let mut ran = 0i32;
    for work in ready {
        let env = work.env_address as NapiEnv;
        if with_env(env, |env| env.serial) != Some(work.env_serial) {
            ACTIVE_WORK.fetch_sub(1, Ordering::AcqRel);
            continue;
        }
        let status = if work.state.load(Ordering::Acquire) == WORK_CANCELLED {
            NapiStatus::Cancelled
        } else {
            NapiStatus::Ok
        };
        let mut scope = std::ptr::null_mut();
        let opened = unsafe { napi_open_handle_scope(env, &mut scope) } == NapiStatus::Ok;
        if let Some(complete) = work.complete {
            with_active_module(env, work.module, || unsafe {
                complete(env, status, work.data as *mut c_void);
            });
        }
        if opened {
            unsafe {
                napi_close_handle_scope(env, scope);
            }
        }
        work.state.store(WORK_COMPLETE, Ordering::Release);
        ACTIVE_WORK.fetch_sub(1, Ordering::AcqRel);
        ran = ran.saturating_add(1);
        // Node completes async work with the uncaught-exception policy
        // enforced for every module version.
        settle_callback_exception(env, work.module, true);
    }
    ran
}

pub(crate) fn has_active_async_work() -> bool {
    ACTIVE_WORK.load(Ordering::Acquire) != 0
}

pub(crate) fn cancel_env_async_work(env: NapiEnv) {
    let work = with_env(env, |env| {
        env.async_works
            .iter()
            .map(|record| Arc::clone(&record.inner))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    for work in work {
        if work
            .state
            .compare_exchange(
                WORK_QUEUED,
                WORK_CANCELLED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
        {
            enqueue_completion(work);
        }
    }
}

/// Wait until no async work of `env` is open: the end of its thread.
///
/// The thread drains its completions here for the last time and then closes the
/// libraries of its addons, so every `execute` has returned by then, as when
/// Node frees an environment. Work that has not started is cancelled. The callbacks that run here can queue
/// more, and an `execute` can wait for this thread to serve a thread-safe
/// function, so each round also drains what is pending.
pub(crate) fn settle_env_async_work(env: NapiEnv) {
    loop {
        cancel_env_async_work(env);
        let open = with_env(env, |env| {
            env.async_works
                .iter()
                .filter(|record| {
                    !matches!(
                        record.inner.state.load(Ordering::Acquire),
                        WORK_CREATED | WORK_COMPLETE
                    )
                })
                .map(|record| Arc::clone(&record.inner))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
        if open.is_empty() {
            return;
        }
        let running = |work: &Arc<AsyncWorkInner>| {
            matches!(
                work.state.load(Ordering::Acquire),
                WORK_QUEUED | WORK_RUNNING
            )
        };
        for work in open.iter().filter(|work| !running(work)) {
            enqueue_completion(Arc::clone(work));
        }
        super::process_pending();
        let guard = EXECUTE_RETURNED_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if open.iter().all(running) {
            drop(EXECUTE_RETURNED.wait_timeout(guard, Duration::from_millis(5)));
        }
    }
}
