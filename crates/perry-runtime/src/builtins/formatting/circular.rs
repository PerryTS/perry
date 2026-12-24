//! Back-edges of `util.inspect` (#1204): Node prints `<ref *N>` at the head of
//! a cycle and `[Circular *N]` where it closes.

use super::colors::special;
use super::frame_stack::{Frame, FrameStack};
use std::cell::RefCell;

/// The containers of one top-level inspection. A hook or getter between two
/// entries can collect, so `scan_inspect_runs_mut` marks and rewrites them.
struct Run {
    /// The containers being formatted, outermost first.
    open: Vec<u64>,
    /// The containers a back-edge reached; reference `N` is entry `N - 1`.
    refs: Vec<u64>,
}

crate::perry_thread_local! {
    static RUNS: RefCell<FrameStack<Run>> = const { RefCell::new(FrameStack::new()) };
}

/// One top-level `format_jsvalue` / `format_jsvalue_for_json` call. A hook
/// that inspects something else opens its own run, with references of its own.
pub(super) struct InspectRun(Frame);

impl InspectRun {
    pub(super) fn begin(value: f64) -> Self {
        let run = Run {
            open: Vec::new(),
            refs: Vec::new(),
        };
        Self(RUNS.with(|runs| runs.borrow_mut().begin(run, value)))
    }
}

impl Drop for InspectRun {
    fn drop(&mut self) {
        RUNS.with(|runs| runs.borrow_mut().end(&self.0));
    }
}

/// Landing pad: close the runs a throw abandoned (their `drop` never runs),
/// or they would keep their containers alive and take the references of the
/// inspection that caught it.
pub(crate) fn retire_inspect_runs(height: usize) {
    RUNS.with(|runs| runs.borrow_mut().retire(height));
}

fn with_run<R>(f: impl FnOnce(&mut Run) -> R) -> R {
    RUNS.with(|runs| {
        let mut runs = runs.borrow_mut();
        if runs.last().is_none() {
            // A formatter called directly, below the top level.
            runs.begin_unowned(Run {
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
    let entered = with_run(|run| {
        if !run.open.contains(&bits) {
            run.open.push(bits);
            return Ok(());
        }
        let index = run.refs.iter().position(|&seen| seen == bits);
        let index = index.unwrap_or_else(|| {
            run.refs.push(bits);
            run.refs.len() - 1
        });
        Err(index + 1)
    });
    entered.map_err(|reference| special(format!("[Circular *{reference}]")))
}

/// Leave the innermost open container, whose text is `body`.
pub(super) fn finish(body: String) -> String {
    let reference = with_run(|run| {
        let bits = run.open.pop();
        run.refs.iter().position(|&seen| Some(seen) == bits)
    });
    match reference {
        Some(index) => format!("{} {body}", special(format!("<ref *{}>", index + 1))),
        None => body,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn open_containers() -> Vec<usize> {
        RUNS.with(|runs| runs.borrow().iter().map(|run| run.open.len()).collect())
    }

    /// A caught throw closes the inspection it left, and only that one.
    #[test]
    fn a_landing_pad_retires_the_runs_the_throw_abandoned() {
        let value = crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
        let addr = crate::value::js_nanbox_get_pointer(value) as usize;

        let outside = crate::gc::runtime_handle_stack_len();
        let outer = InspectRun::begin(value);
        assert!(enter(addr).is_ok());

        // The hook of `outer` catches what a nested inspection throws.
        let in_hook = crate::gc::runtime_handle_stack_len();
        let nested = std::mem::ManuallyDrop::new(InspectRun::begin(value));
        assert!(enter(addr).is_ok());
        assert_eq!(open_containers(), [1, 1]);
        crate::gc::runtime_handle_stack_restore_to(in_hook);
        assert_eq!(open_containers(), [1]);
        assert_eq!(enter(addr), Err("[Circular *1]".to_string()));
        assert_eq!(finish(String::new()), "<ref *1> ");
        assert_eq!(nested.0.index, 1);

        // `outer` throws too.
        std::mem::forget(outer);
        crate::gc::runtime_handle_stack_restore_to(outside);
        assert!(open_containers().is_empty());
    }
}
