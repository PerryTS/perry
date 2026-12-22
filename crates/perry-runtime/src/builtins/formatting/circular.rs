//! Back-edges of `util.inspect` (#1204): Node prints `<ref *N>` at the head of
//! a cycle and `[Circular *N]` where it closes.

use crate::gc::RuntimeHandleScope;
use std::cell::RefCell;

/// The containers of one top-level inspection. A hook or getter between two
/// entries can collect, so `scan_inspect_runs_mut` marks and rewrites them.
struct Run {
    /// The handle stack's height when the run began.
    handles: usize,
    /// The containers being formatted, outermost first.
    open: Vec<u64>,
    /// The containers a back-edge reached; reference `N` is entry `N - 1`.
    refs: Vec<u64>,
}

crate::perry_thread_local! {
    static RUNS: RefCell<Vec<Run>> = const { RefCell::new(Vec::new()) };
}

/// One top-level `format_jsvalue` / `format_jsvalue_for_json` call. A hook
/// that inspects something else opens its own run, with references of its own.
pub(super) struct InspectRun {
    index: usize,
    _root: RuntimeHandleScope,
}

impl InspectRun {
    pub(super) fn begin(value: f64) -> Self {
        let handles = crate::gc::runtime_handle_stack_len();
        let index = RUNS.with(|runs| {
            let mut runs = runs.borrow_mut();
            // A throw skips `drop` but truncates the handle stack. A run still
            // in progress holds the handle pushed below, so the stack is
            // higher than it was when that run began.
            while runs.last().is_some_and(|run| run.handles >= handles) {
                runs.pop();
            }
            runs.push(Run {
                handles,
                open: Vec::new(),
                refs: Vec::new(),
            });
            runs.len() - 1
        });
        let root = RuntimeHandleScope::new();
        root.root_nanbox_f64(value);
        Self { index, _root: root }
    }
}

impl Drop for InspectRun {
    fn drop(&mut self) {
        RUNS.with(|runs| runs.borrow_mut().truncate(self.index));
    }
}

/// Run user code from inside an inspection. A nested inspection that threw
/// there left its run open.
pub(super) fn call_user_code<R>(call: impl FnOnce() -> R) -> R {
    let depth = RUNS.with(|runs| runs.borrow().len());
    let result = call();
    RUNS.with(|runs| runs.borrow_mut().truncate(depth));
    result
}

fn with_run<R>(f: impl FnOnce(&mut Run) -> R) -> R {
    RUNS.with(|runs| {
        let mut runs = runs.borrow_mut();
        if runs.is_empty() {
            // A formatter called directly, below the top level.
            runs.push(Run {
                handles: usize::MAX,
                open: Vec::new(),
                refs: Vec::new(),
            });
        }
        f(runs.last_mut().expect("a run is open"))
    })
}

/// Enter the container at `addr`. `Err` is the text of a back-edge to one
/// already open; after `Ok` the caller ends with [`finish`].
pub(super) fn enter(addr: usize) -> Result<(), String> {
    let bits = crate::value::js_nanbox_pointer(addr as i64).to_bits();
    with_run(|run| {
        if !run.open.contains(&bits) {
            run.open.push(bits);
            return Ok(());
        }
        let index = run.refs.iter().position(|&seen| seen == bits);
        let index = index.unwrap_or_else(|| {
            run.refs.push(bits);
            run.refs.len() - 1
        });
        Err(format!("[Circular *{}]", index + 1))
    })
}

/// Leave the innermost open container, whose text is `body`.
pub(super) fn finish(body: String) -> String {
    with_run(|run| {
        let bits = run.open.pop();
        match run.refs.iter().position(|&seen| Some(seen) == bits) {
            Some(index) => format!("<ref *{}> {}", index + 1, body),
            None => body,
        }
    })
}

pub(crate) fn scan_inspect_runs_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    RUNS.with(|runs| {
        for run in runs.borrow_mut().iter_mut() {
            for bits in run.open.iter_mut().chain(run.refs.iter_mut()) {
                visitor.visit_nanbox_u64_slot(bits);
            }
        }
    });
}
