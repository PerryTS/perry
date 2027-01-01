//! ES cyclic module evaluation. Records live beside the compiled module's
//! globals; dependency visitors name records directly, without a registry.
use crate::closure::body_call::js_bare_body_fn;
use crate::closure::{
    ClosureHeader, JsFunctionInfo, JsThis, js_closure_alloc, js_closure_get_capture_f64,
    js_closure_get_capture_ptr, js_closure_set_capture_f64, js_closure_set_capture_ptr,
};
use crate::promise::{self, Promise};
use crate::value::{js_nanbox_get_pointer, js_nanbox_pointer};
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};

const UNDEFINED: f64 = f64::from_bits(crate::value::TAG_UNDEFINED);
const NEW: u64 = 0;
const EVALUATING: u64 = 1;
const ASYNC: u64 = 2;
const EVALUATED: u64 = perry_abi::ASYNC_MODULE_EVALUATED;
const FAILED: u64 = 4;
const ASYNC_DONE: u64 = u64::MAX;
static ASYNC_ORDER: AtomicU64 = AtomicU64::new(1);

/// Lives in the module global codegen emits (`perry_abi::ASYNC_MODULE_WORDS`).
/// `status` is first because compiled code reads it. Every JSValue field is
/// registered independently as a mutable global GC root.
#[repr(C)]
struct AsyncModule {
    status: u64,
    body: usize,
    visit: usize,
    namespace: *mut f64,
    flags: u64,
    dfs: u64,
    ancestor: u64,
    async_order: u64,
    pending: u64,
    cycle_root: *mut AsyncModule,
    parents: *mut Parent,
    capability: f64,
    error: f64,
    body_promise: f64,
    reserved: u64,
}
const _: () = {
    use std::mem::{align_of, offset_of, size_of};
    assert!(offset_of!(AsyncModule, status) == perry_abi::ASYNC_MODULE_STATUS_OFFSET);
    assert!(size_of::<AsyncModule>() <= perry_abi::ASYNC_MODULE_WORDS * 8);
    assert!(align_of::<AsyncModule>() <= 8);
};
/// Size of the module record: the layout's owner states it for the census.
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) const MODULE_RECORD_SIZE: usize = std::mem::size_of::<AsyncModule>();
struct Parent {
    module: *mut AsyncModule,
    next: *mut Parent,
}
/// One ModuleRequest of [[RequestedModules]].
struct Request {
    module: *mut AsyncModule,
    /// Requested by `import defer`.
    deferred: bool,
}
type Seen = crate::fast_hash::PtrHashSet<usize>;
struct Walk {
    stack: Vec<*mut AsyncModule>,
    index: u64,
    failed: *mut AsyncModule,
}

unsafe fn store_root(slot: *mut f64, value: f64) {
    // GC_STORE_AUDIT(ROOT): `js_async_module_configure` registers each JSValue
    // field as a global root; the root barrier above runs first.
    slot.write(value);
}

fn promise_ptr(value: f64) -> *mut Promise {
    js_nanbox_get_pointer(value) as *mut Promise
}

/// # Safety
/// All addresses are emitted by the compiler; record storage lives for the
/// lifetime of this thread's module globals and starts zero-initialized.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_async_module_configure(
    addr: i64,
    body: i64,
    visit: i64,
    namespace: i64,
    flags: u64,
) {
    let m = addr as *mut AsyncModule;
    if (*m).body != 0 {
        return;
    }
    (*m).body = body as usize;
    (*m).visit = visit as usize;
    (*m).namespace = namespace as *mut f64;
    (*m).flags = flags;
    (*m).capability = UNDEFINED;
    (*m).error = UNDEFINED;
    (*m).body_promise = UNDEFINED;
    for slot in [
        ptr::addr_of_mut!((*m).capability),
        ptr::addr_of_mut!((*m).error),
        ptr::addr_of_mut!((*m).body_promise),
    ] {
        crate::gc::js_gc_register_global_root(slot as i64);
    }
}

unsafe fn fail(m: *mut AsyncModule, error: f64) {
    if (*m).status == FAILED {
        return;
    }
    store_root(ptr::addr_of_mut!((*m).error), error);
    (*m).status = FAILED;
    let mut link = (*m).parents;
    (*m).parents = ptr::null_mut();
    while !link.is_null() {
        let parent = Box::from_raw(link);
        fail(parent.module, (*m).error);
        link = parent.next;
    }
    if (*m).capability.to_bits() != UNDEFINED.to_bits() {
        promise::js_promise_reject(promise_ptr((*m).capability), (*m).error);
    }
}

unsafe fn run_body(m: *mut AsyncModule) -> Result<f64, crate::exception::Caught> {
    let body = js_bare_body_fn!((*m).body as *const u8;);
    // A record evaluation is one census init, as in the guarded path. It
    // closes at the body's synchronous return: a top-level await's
    // continuation is a job row.
    #[cfg(perry_gc_instruments)]
    crate::snap_census::record_enter(m as usize, (*m).body, (*m).reserved as u8);
    let result = crate::exception::catch_thrown(body);
    #[cfg(perry_gc_instruments)]
    crate::snap_census::init_exit(result.is_err());
    result
}

unsafe fn handler(
    info: &'static JsFunctionInfo,
    m: *mut AsyncModule,
    result: f64,
) -> *const ClosureHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(result);
    let closure = js_closure_alloc(info, 2);
    js_closure_set_capture_ptr(closure, 0, m as i64);
    js_closure_set_capture_f64(closure, 1, result.get_nanbox_f64());
    closure
}

unsafe fn execute_async(m: *mut AsyncModule) {
    // ExecuteAsyncModule starts immediately and only its continuation is a
    // promise job. In particular, it never pumps while DFS visits siblings.
    let promise = match run_body(m) {
        Ok(promise) => promise,
        Err(error) => js_nanbox_pointer(promise::js_promise_rejected(error.value()) as i64),
    };
    {
        store_root(ptr::addr_of_mut!((*m).body_promise), promise);
        let scope = crate::gc::RuntimeHandleScope::new();
        let fulfilled =
            scope.root_nanbox_f64(js_nanbox_pointer(handler(&FULFILLED, m, UNDEFINED) as i64));
        let rejected = handler(&REJECTED, m, UNDEFINED);
        promise::then::js_promise_attach_handlers(
            promise_ptr((*m).body_promise),
            js_nanbox_get_pointer(fulfilled.get_nanbox_f64()) as *const ClosureHeader,
            rejected,
        );
    }
}

/// One [[RequestedModules]] entry, emitted in source order by codegen.
/// # Safety
/// `requests` is the list `requested_modules` passed to the visitor;
/// `dependency` is an emitted record.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_async_module_request(requests: i64, dependency: i64, deferred: i32) {
    (*(requests as *mut Vec<Request>)).push(Request {
        module: dependency as *mut AsyncModule,
        deferred: deferred != 0,
    });
}

unsafe fn requested_modules(m: *mut AsyncModule) -> Vec<Request> {
    let mut requests = Vec::new();
    let visit: extern "C" fn(i64, i64) = std::mem::transmute((*m).visit);
    visit(m as i64, ptr::addr_of_mut!(requests) as i64);
    requests
}

/// GatherAsynchronousTransitiveDependencies: what an `import defer` of `m`
/// evaluates with its importer, because a namespace read cannot await it.
unsafe fn gather_async_dependencies(
    m: *mut AsyncModule,
    seen: &mut Seen,
    found: &mut Vec<*mut AsyncModule>,
) {
    // Without the graph flag no request of `m` leads to a top-level await.
    if (*m).flags & 2 == 0 || !seen.insert(m as usize) {
        return;
    }
    let own_await = (*m).flags & 1 != 0;
    if cycle_settled(m) && !(own_await && (*m).status == FAILED) {
        return;
    }
    // A module that an evaluation has reached counts as an ordinary import:
    // the importer waits for its cycle and takes its error.
    if own_await || (*m).status != NEW {
        found.push(m);
        return;
    }
    for request in requested_modules(m) {
        gather_async_dependencies(request.module, seen, found);
    }
}

/// InnerModuleEvaluation's evaluationList. It is complete before its first
/// member runs, so the states it reads are those at the start.
unsafe fn evaluation_list(m: *mut AsyncModule) -> Vec<*mut AsyncModule> {
    let mut list = Vec::new();
    let mut listed = Seen::default();
    let mut seen = Seen::default();
    for request in requested_modules(m) {
        let mut found = Vec::new();
        if request.deferred {
            gather_async_dependencies(request.module, &mut seen, &mut found);
        } else {
            found.push(request.module);
        }
        list.extend(found.into_iter().filter(|&d| listed.insert(d as usize)));
    }
    list
}

unsafe fn inner(w: *mut Walk, m: *mut AsyncModule) {
    if !(*w).failed.is_null() {
        return;
    }
    if (*m).status == FAILED {
        (*w).failed = m;
        return;
    }
    if (*m).status != NEW {
        return;
    }
    (*m).status = EVALUATING;
    // The walk that first reaches a record decides its census reach.
    #[cfg(perry_gc_instruments)]
    {
        (*m).reserved = crate::snap_census::walk_origin() as u64;
    }
    (*m).dfs = (*w).index;
    (*m).ancestor = (*w).index;
    (*w).index += 1;
    (*w).stack.push(m);
    for dependency in evaluation_list(m) {
        evaluate_dependency(w, m, dependency);
        if !(*w).failed.is_null() {
            return;
        }
    }
    if (*m).flags & 1 != 0 || (*m).pending != 0 {
        (*m).async_order = ASYNC_ORDER.fetch_add(1, Ordering::Relaxed);
        if (*m).pending == 0 {
            execute_async(m);
        }
    } else if let Err(error) = run_body(m) {
        fail(m, error.value());
        (*w).failed = m;
        return;
    }
    if (*m).ancestor == (*m).dfs {
        loop {
            let member = (*w).stack.pop().expect("module evaluation stack");
            if (*member).status != FAILED {
                (*member).status = if (*member).async_order == 0 {
                    EVALUATED
                } else {
                    ASYNC
                };
                #[cfg(perry_gc_instruments)]
                crate::snap_census::record_settle(member as usize, (*member).status == ASYNC);
            }
            (*member).cycle_root = m;
            if member == m {
                break;
            }
        }
    }
}

/// One member of `parent`'s evaluationList.
unsafe fn evaluate_dependency(w: *mut Walk, parent: *mut AsyncModule, mut dep: *mut AsyncModule) {
    inner(w, dep);
    if !(*w).failed.is_null() {
        return;
    }
    if (*dep).status == EVALUATING {
        (*parent).ancestor = (*parent).ancestor.min((*dep).ancestor);
    } else {
        dep = (*dep).cycle_root;
        if (*dep).status == FAILED {
            (*w).failed = dep;
            return;
        }
    }
    if (*dep).async_order != 0 && (*dep).async_order != ASYNC_DONE {
        (*parent).pending += 1;
        let link = Box::into_raw(Box::new(Parent {
            module: parent,
            next: ptr::null_mut(),
        }));
        // Parent insertion order also determines rejection capability order.
        let mut tail = ptr::addr_of_mut!((*dep).parents);
        while !(*tail).is_null() {
            tail = ptr::addr_of_mut!((**tail).next);
        }
        *tail = link;
    }
}

unsafe fn evaluate(mut m: *mut AsyncModule) -> *mut AsyncModule {
    if (*m).status != NEW && (*m).status != EVALUATING && !(*m).cycle_root.is_null() {
        m = (*m).cycle_root;
    }
    if (*m).capability.to_bits() == UNDEFINED.to_bits() {
        store_root(
            ptr::addr_of_mut!((*m).capability),
            js_nanbox_pointer(promise::js_promise_new() as i64),
        );
        // The host owns this hidden evaluation capability. Only import()'s
        // returned promise can be an unhandled user rejection.
        let rejected = handler(&REJECTED, m, UNDEFINED);
        promise::then::js_promise_attach_handlers(
            promise_ptr((*m).capability),
            ptr::null(),
            rejected,
        );
    }
    if (*m).status == NEW {
        let mut walk = Walk {
            stack: Vec::new(),
            index: 0,
            failed: ptr::null_mut(),
        };
        inner(&mut walk, m);
        if !walk.failed.is_null() {
            for member in walk.stack.drain(..) {
                fail(member, (*walk.failed).error);
            }
            fail(m, (*walk.failed).error);
        }
    }
    if (*m).status == EVALUATED {
        promise::js_promise_resolve(promise_ptr((*m).capability), UNDEFINED);
    } else if (*m).status == FAILED {
        promise::js_promise_reject(promise_ptr((*m).capability), (*m).error);
    }
    m
}

unsafe fn gather(m: *mut AsyncModule, available: &mut Vec<*mut AsyncModule>) {
    let mut link = (*m).parents;
    while !link.is_null() {
        let a = (*link).module;
        link = (*link).next;
        let root = (*a).cycle_root;
        if (*a).status == FAILED
            || (!root.is_null() && (*root).status == FAILED)
            || available.contains(&a)
        {
            continue;
        }
        (*a).pending -= 1;
        if (*a).pending == 0 {
            available.push(a);
            if (*a).flags & 1 == 0 {
                gather(a, available);
            }
        }
    }
}

extern "C" fn fulfilled(c: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    unsafe {
        let m = js_closure_get_capture_ptr(c, 0) as *mut AsyncModule;
        if (*m).status == FAILED {
            return UNDEFINED;
        }
        complete(m);
        let mut available = Vec::new();
        gather(m, &mut available);
        crate::cold_sort::sort_by_dyn(&mut available, &mut |a, b| {
            (**a).async_order.cmp(&(**b).async_order)
        });
        for a in available {
            if (*a).status == FAILED {
                continue;
            }
            if (*a).flags & 1 != 0 {
                execute_async(a);
            } else {
                match run_body(a) {
                    Ok(_) => complete(a),
                    Err(error) => fail(a, error.value()),
                }
            }
        }
    }
    UNDEFINED
}
unsafe fn complete(m: *mut AsyncModule) {
    (*m).async_order = ASYNC_DONE;
    (*m).status = EVALUATED;
    if (*m).capability.to_bits() != UNDEFINED.to_bits() {
        promise::js_promise_resolve(promise_ptr((*m).capability), UNDEFINED);
    }
}
extern "C" fn rejected(c: *const ClosureHeader, _this: JsThis, value: f64) -> f64 {
    unsafe {
        fail(js_closure_get_capture_ptr(c, 0) as *mut AsyncModule, value);
    }
    UNDEFINED
}

extern "C" fn import_job(c: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    unsafe {
        let m = js_closure_get_capture_ptr(c, 0) as *mut AsyncModule;
        let scope = crate::gc::RuntimeHandleScope::new();
        let result = scope.root_nanbox_f64(js_closure_get_capture_f64(c, 1));
        #[cfg(perry_gc_instruments)]
        let _walk = crate::snap_census::walk_scope(crate::snap_census::WALK_IMPORT, m as usize);
        let first = (*m).status == NEW;
        let root = evaluate(m);
        let jobs = import_settle_jobs(m as i64, first);
        let on_settled = |info| {
            let closure = js_closure_alloc(info, 3);
            js_closure_set_capture_ptr(closure, 0, m as i64);
            js_closure_set_capture_f64(closure, 1, result.get_nanbox_f64());
            // One job less: the reaction itself is one.
            js_closure_set_capture_f64(closure, 2, f64::from(jobs - 1));
            closure
        };
        let fulfilled =
            scope.root_nanbox_f64(js_nanbox_pointer(on_settled(&IMPORT_FULFILLED) as i64));
        let rejected = on_settled(&IMPORT_REJECTED);
        promise::then::js_promise_attach_handlers(
            promise_ptr((*root).capability),
            js_nanbox_get_pointer(fulfilled.get_nanbox_f64()) as *const ClosureHeader,
            rejected,
        );
    }
    UNDEFINED
}
extern "C" fn import_fulfilled(c: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    unsafe {
        let m = js_closure_get_capture_ptr(c, 0) as *mut AsyncModule;
        let namespace = if (*m).namespace.is_null() {
            UNDEFINED
        } else {
            *(*m).namespace
        };
        settle_import(c, Ok(namespace));
    }
    UNDEFINED
}
extern "C" fn import_rejected(c: *const ClosureHeader, _this: JsThis, value: f64) -> f64 {
    settle_import(c, Err(value));
    UNDEFINED
}
fn settle_import(c: *const ClosureHeader, outcome: Result<f64, f64>) {
    let result = js_closure_get_capture_f64(c, 1);
    let target = js_closure_get_capture_ptr(c, 0);
    settle_import_after(
        js_closure_get_capture_f64(c, 2) as u8,
        target,
        result,
        outcome,
    );
}

/// The promise job, counted from the `import()`, that evaluates its target.
/// This and [`import_settle_jobs`] are the turns of Node's ES module loader: a
/// program sees them in the order of its own jobs, and in an entry's error
/// being reported before the `import()` of that entry fails.
const IMPORT_EVALUATION_JOB: u8 = 5;

crate::perry_thread_local! {
    /// The targets whose first `import()` has not settled.
    static FIRST_IMPORTS: std::cell::RefCell<Vec<i64>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The promise jobs between the end of an evaluation and the settling of the
/// `import()`. The first import of a module has more of them in Node, and
/// another one made meanwhile settles after it.
pub(crate) fn import_settle_jobs(target: i64, first: bool) -> u8 {
    FIRST_IMPORTS.with(|open| {
        let mut open = open.borrow_mut();
        if first {
            open.push(target);
        }
        if open.contains(&target) { 5 } else { 2 }
    })
}

/// Queue `job`, the evaluation of an `import()` target.
pub(crate) fn queue_import_evaluation(job: *const ClosureHeader) {
    run_after_jobs(IMPORT_EVALUATION_JOB, job);
}

/// Settle the promise `result` of an `import()` of `target` in the `jobs`th job
/// from now.
pub(crate) fn settle_import_after(jobs: u8, target: i64, result: f64, outcome: Result<f64, f64>) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(result);
    let (info, value) = match outcome {
        Ok(namespace) => (&IMPORT_RESOLVE, namespace),
        Err(error) => (&IMPORT_REJECT, error),
    };
    let value = scope.root_nanbox_f64(value);
    let job = js_closure_alloc(info, 3);
    js_closure_set_capture_f64(job, 0, value.get_nanbox_f64());
    js_closure_set_capture_f64(job, 1, result.get_nanbox_f64());
    js_closure_set_capture_ptr(job, 2, target);
    run_after_jobs(jobs, job);
}
fn first_import_settles(c: *const ClosureHeader) {
    let target = js_closure_get_capture_ptr(c, 2);
    FIRST_IMPORTS.with(|open| open.borrow_mut().retain(|&t| t != target));
}
extern "C" fn import_resolve(c: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    first_import_settles(c);
    // ECMA-262 13.3.10.1.1 ContinueDynamicImport step 6.d calls the
    // capability's resolve function on the namespace: a module that
    // exports a callable `then` is a thenable (27.2.1.3.2 steps 9-13).
    promise::assimilate::promise_resolve_assimilating(
        promise_ptr(js_closure_get_capture_f64(c, 1)),
        js_closure_get_capture_f64(c, 0),
    );
    UNDEFINED
}
extern "C" fn import_reject(c: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    first_import_settles(c);
    promise::js_promise_reject(
        promise_ptr(js_closure_get_capture_f64(c, 1)),
        js_closure_get_capture_f64(c, 0),
    );
    UNDEFINED
}

/// Run `job` as the `jobs`th promise job from now.
fn run_after_jobs(jobs: u8, job: *const ClosureHeader) {
    if jobs <= 1 {
        crate::builtins::js_queue_microtask(job as i64);
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let job = scope.root_nanbox_f64(js_nanbox_pointer(job as i64));
    let wait = js_closure_alloc(&WAIT_JOB, 2);
    js_closure_set_capture_f64(wait, 0, f64::from(jobs - 1));
    js_closure_set_capture_f64(wait, 1, job.get_nanbox_f64());
    crate::builtins::js_queue_microtask(wait as i64);
}
extern "C" fn wait_job(c: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    let job = js_nanbox_get_pointer(js_closure_get_capture_f64(c, 1)) as *const ClosureHeader;
    run_after_jobs(js_closure_get_capture_f64(c, 0) as u8, job);
    UNDEFINED
}
extern "C" fn import_defer_job(c: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    unsafe {
        let m = js_closure_get_capture_ptr(c, 0) as *mut AsyncModule;
        let scope = crate::gc::RuntimeHandleScope::new();
        let result = scope.root_nanbox_f64(js_closure_get_capture_f64(c, 1));
        let namespace = scope.root_nanbox_f64(js_closure_get_capture_f64(c, 2));
        let mut dependencies = Vec::new();
        gather_async_dependencies(m, &mut Seen::default(), &mut dependencies);
        if dependencies.is_empty() {
            promise::js_promise_resolve(
                promise_ptr(result.get_nanbox_f64()),
                namespace.get_nanbox_f64(),
            );
            return UNDEFINED;
        }
        #[cfg(perry_gc_instruments)]
        let _walk = crate::snap_census::walk_scope(crate::snap_census::WALK_IMPORT, m as usize);
        // Every dependency starts before the first one is awaited.
        let mut roots = Vec::with_capacity(dependencies.len());
        for &dependency in &dependencies {
            roots.push(evaluate(dependency));
        }
        // The one closure counts the evaluations that are still open.
        let counter = js_closure_alloc(&IMPORT_DEFER_FULFILLED, 3);
        js_closure_set_capture_f64(counter, 0, roots.len() as f64);
        js_closure_set_capture_f64(counter, 1, result.get_nanbox_f64());
        js_closure_set_capture_f64(counter, 2, namespace.get_nanbox_f64());
        let counter = scope.root_nanbox_f64(js_nanbox_pointer(counter as i64));
        for root in roots {
            let rejected = handler(&IMPORT_DEFER_REJECTED, m, result.get_nanbox_f64());
            promise::then::js_promise_attach_handlers(
                promise_ptr((*root).capability),
                js_nanbox_get_pointer(counter.get_nanbox_f64()) as *const ClosureHeader,
                rejected,
            );
        }
    }
    UNDEFINED
}
extern "C" fn import_defer_rejected(c: *const ClosureHeader, _this: JsThis, value: f64) -> f64 {
    promise::js_promise_reject(promise_ptr(js_closure_get_capture_f64(c, 1)), value);
    UNDEFINED
}
extern "C" fn import_defer_fulfilled(c: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    let open = js_closure_get_capture_f64(c, 0) - 1.0;
    js_closure_set_capture_f64(c.cast_mut(), 0, open);
    if open == 0.0 {
        // A deferred namespace has no `then`, so it is never a thenable.
        promise::js_promise_resolve(
            promise_ptr(js_closure_get_capture_f64(c, 1)),
            js_closure_get_capture_f64(c, 2),
        );
    }
    UNDEFINED
}
macro_rules! callback_info {
    ($name:ident, $body:ident) => {
        static $name: JsFunctionInfo =
            JsFunctionInfo::of($body as crate::codegen_abi::JsBody1<ClosureHeader>)
                .with_declared(1)
                .with_flags(crate::closure::FN_NON_CONSTRUCTOR);
    };
}
callback_info!(FULFILLED, fulfilled);
callback_info!(REJECTED, rejected);
callback_info!(IMPORT_JOB, import_job);
callback_info!(IMPORT_FULFILLED, import_fulfilled);
callback_info!(IMPORT_REJECTED, import_rejected);
callback_info!(IMPORT_RESOLVE, import_resolve);
callback_info!(IMPORT_REJECT, import_reject);
callback_info!(WAIT_JOB, wait_job);
callback_info!(IMPORT_DEFER_JOB, import_defer_job);
callback_info!(IMPORT_DEFER_FULFILLED, import_defer_fulfilled);
callback_info!(IMPORT_DEFER_REJECTED, import_defer_rejected);
callback_info!(ENTRY_REJECTED, entry_rejected);
callback_info!(ENTRY_ERROR_JOB, entry_error_job);

/// Raise an error of an ES module entry's evaluation as an uncaught exception,
/// in the `jobs`th promise job from now. Node evaluates the entry inside async
/// functions, so its report follows the reactions of the four promises between
/// the evaluation and `triggerUncaughtException`; jobs the program queued
/// before the throw run first.
pub(crate) fn report_entry_error(error: f64, jobs: u8) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(error);
    let job = js_closure_alloc(&ENTRY_ERROR_JOB, 1);
    js_closure_set_capture_f64(job, 0, error.get_nanbox_f64());
    run_after_jobs(jobs, job);
}
extern "C" fn entry_error_job(c: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    crate::os_hook_slots::emit_esm_entry_error(js_closure_get_capture_f64(c, 0));
    UNDEFINED
}
/// The first of the four jobs, for a rejected evaluation capability.
extern "C" fn entry_rejected(_c: *const ClosureHeader, _this: JsThis, value: f64) -> f64 {
    report_entry_error(value, 3);
    UNDEFINED
}

/// # Safety
/// `addr` is the target module's emitted record, returned by its accessor.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_async_module_import(addr: i64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(js_nanbox_pointer(promise::js_promise_new() as i64));
    let job = handler(
        &IMPORT_JOB,
        addr as *mut AsyncModule,
        result.get_nanbox_f64(),
    );
    queue_import_evaluation(job);
    result.get_nanbox_f64()
}

/// `import.defer()`: evaluates the asynchronous dependencies of the target and
/// answers with its deferred namespace once they are done.
///
/// # Safety
/// `addr` is the target module's emitted record, `namespace` its deferred
/// namespace.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_async_module_import_defer(addr: i64, namespace: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let namespace = scope.root_nanbox_f64(namespace);
    let result = scope.root_nanbox_f64(js_nanbox_pointer(promise::js_promise_new() as i64));
    let job = js_closure_alloc(&IMPORT_DEFER_JOB, 3);
    js_closure_set_capture_ptr(job, 0, addr);
    js_closure_set_capture_f64(job, 1, result.get_nanbox_f64());
    js_closure_set_capture_f64(job, 2, namespace.get_nanbox_f64());
    crate::builtins::js_queue_microtask(job as i64);
    result.get_nanbox_f64()
}

/// The module and the cycle it belongs to have been evaluated.
unsafe fn cycle_settled(m: *mut AsyncModule) -> bool {
    let root = (*m).cycle_root;
    settled(m) && (root.is_null() || settled(root))
}

/// ReadyForSyncExecution.
unsafe fn ready_for_sync_execution(m: *mut AsyncModule, seen: &mut Seen) -> bool {
    if !seen.insert(m as usize) || cycle_settled(m) {
        return true;
    }
    if (*m).status != NEW || (*m).flags & 1 != 0 {
        return false;
    }
    for request in requested_modules(m) {
        if !ready_for_sync_execution(request.module, seen) {
            return false;
        }
    }
    true
}

/// EnsureDeferredNamespaceEvaluation: evaluates the module now unless that is
/// done, throws its evaluation error, and answers with its namespace.
///
/// # Safety
/// `addr` is the emitted record of a module that has a namespace.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_async_module_deferred_evaluate(addr: i64) -> f64 {
    let mut m = addr as *mut AsyncModule;
    let namespace = (*m).namespace;
    if !cycle_settled(m) {
        if !ready_for_sync_execution(m, &mut Seen::default()) {
            return crate::object::deferred_namespace::js_deferred_namespace_not_ready();
        }
        #[cfg(perry_gc_instruments)]
        let _walk = crate::snap_census::walk_scope(crate::snap_census::WALK_REQUIRE, m as usize);
        m = evaluate(m);
    } else if !(*m).cycle_root.is_null() {
        m = (*m).cycle_root;
    }
    if (*m).status == FAILED {
        crate::exception::throw_open((*m).error);
    }
    *namespace
}

unsafe fn settled(m: *mut AsyncModule) -> bool {
    let status = (*m).status;
    status == EVALUATED || status == FAILED
}

/// Evaluates the entry module of a worker. Called again on the same thread it
/// is `worker.reload()`: the module evaluates once more, and those it imports
/// stay evaluated.
///
/// # Safety
/// `addr` is the compiled entry module's record.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_async_module_entry(addr: i64) {
    let entry = addr as *mut AsyncModule;
    if (*entry).status == EVALUATED {
        (*entry).status = NEW;
        (*entry).dfs = 0;
        (*entry).ancestor = 0;
        (*entry).async_order = 0;
        (*entry).cycle_root = ptr::null_mut();
        // Their wait ended with the evaluation before.
        (*entry).parents = ptr::null_mut();
        store_root(ptr::addr_of_mut!((*entry).capability), UNDEFINED);
        store_root(ptr::addr_of_mut!((*entry).body_promise), UNDEFINED);
    }
    let m = evaluate_entry(addr, false);
    if (*m).status == FAILED {
        crate::exception::throw_open((*m).error);
    }
}

/// `js_async_module_entry` for a program that may take an uncaught error: a
/// failed evaluation is reported to its listeners, and this returns. A CommonJS
/// entry (`esm` 0) is in a record because the program loads a module with a
/// top-level await; its error is a plain exception, reported at once.
///
/// # Safety
/// `addr` is the compiled entry module's record.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_async_module_entry_reporting(addr: i64, esm: i32) {
    let m = evaluate_entry(addr, esm != 0);
    if esm == 0 && (*m).status == FAILED {
        crate::os_hook_slots::emit_process_uncaught_exception((*m).error);
    }
}

unsafe fn evaluate_entry(addr: i64, reports: bool) -> *mut AsyncModule {
    #[cfg(perry_gc_instruments)]
    let walk = {
        crate::snap_census::entry_record(addr as usize);
        crate::snap_census::walk_scope(crate::snap_census::WALK_ENTRY, addr as usize)
    };
    let m = evaluate(addr as *mut AsyncModule);
    #[cfg(perry_gc_instruments)]
    drop(walk);
    if reports {
        let rejected = handler(&ENTRY_REJECTED, m, UNDEFINED);
        promise::then::js_promise_attach_handlers(
            promise_ptr((*m).capability),
            ptr::null(),
            rejected,
        );
    } else {
        // The caller raises the error itself.
        promise::js_promise_mark_internally_handled(promise_ptr((*m).capability));
    }
    // Entry evaluation owns the host's startup await. Dependency traversal
    // has finished before the first checkpoint can resume a suspended body.
    // Each turn is the generated loop's own. No program frame is suspended on
    // the stack here, so its checkpoint may report unhandled rejections.
    // The record's status changes only inside the callbacks this loop runs.
    while !settled(m) {
        crate::event_pump::js_event_loop_due_phases();
        // A settled turn still ends with its poll, check and close phases: the
        // generated loop would run the timers again first.
        let waits = !settled(m);
        // `perry_has_work` sees timer deadlines but not the check and poll
        // queues; a queued completion callback is live work, as it is for the
        // synchronous `await` loop's liveness test.
        if waits
            && crate::event_pump::perry_has_work() == 0
            && crate::timer::js_callback_timer_has_pending() == 0
        {
            crate::event_pump::js_unsettled_top_level_await_exit();
        }
        crate::event_pump::js_event_loop_poll_phases(i32::from(waits));
    }
    m
}

/// # Safety
/// `addr` is the required compiled module's record.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_async_module_require(addr: i64) {
    let m = addr as *mut AsyncModule;
    if (*m).flags & 2 != 0 {
        crate::fs::validate::throw_error_with_code(
            "require() cannot load an ESM graph with top-level await",
            "ERR_REQUIRE_ASYNC_MODULE",
        );
    }
    #[cfg(perry_gc_instruments)]
    let _walk = crate::snap_census::walk_scope(crate::snap_census::WALK_REQUIRE, m as usize);
    let m = evaluate(m);
    if (*m).status == FAILED {
        crate::exception::throw_open((*m).error);
    }
}

#[cfg(test)]
mod tests;
