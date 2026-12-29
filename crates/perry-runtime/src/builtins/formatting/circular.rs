//! Back-edges of `util.inspect` (#1204): Node prints `<ref *N>` at the head of
//! a cycle and `[Circular *N]` where it closes.

use super::colors::special;
use super::frame_stack::{Frame, FrameStack};
use std::cell::RefCell;

/// The containers of one top-level inspection. A hook or getter between two
/// entries can collect, so `scan_inspect_runs_mut` marks and rewrites them.
struct Run {
    /// The containers a visit to is a back-edge, as Node's `ctx.seen`: each
    /// [`finish`] drops the last one. After a caught throw that is one the throw
    /// left, and the container that finished stays.
    seen: Vec<u64>,
    /// The containers being formatted, outermost first: their places in `seen`.
    open: Vec<usize>,
    /// The containers a back-edge reached; reference `N` is entry `N - 1`.
    refs: Vec<u64>,
    /// The next [`finish`] prints no reference.
    is_bare: bool,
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
            seen: Vec::new(),
            open: Vec::new(),
            refs: Vec::new(),
            is_bare: false,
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
                seen: Vec::new(),
                open: Vec::new(),
                refs: Vec::new(),
                is_bare: false,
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
        if !run.seen.contains(&bits) {
            run.open.push(run.seen.len());
            run.seen.push(bits);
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

/// How many containers are open.
pub(super) fn open_count() -> usize {
    with_run(|run| run.open.len())
}

/// A throw was caught where `count` containers were open: it left the others.
pub(super) fn abandon_above(count: usize) {
    with_run(|run| {
        run.open.truncate(count);
        run.is_bare = false;
    });
}

/// The container about to [`finish`] is an Error without a listed property or
/// past the depth limit, which Node prints without its reference.
pub(super) fn finish_without_reference() {
    with_run(|run| run.is_bare = true);
}

/// Leave the innermost open container, whose text is `body`.
pub(super) fn finish(body: String) -> String {
    let reference = with_run(|run| {
        let bits = run.open.pop().map(|at| run.seen[at]);
        run.seen.pop();
        if std::mem::take(&mut run.is_bare) {
            return None;
        }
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
            for bits in run.seen.iter_mut().chain(run.refs.iter_mut()) {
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

    /// The container that caught a throw keeps its own reference, and a later
    /// visit to one the throw left is a back-edge.
    #[test]
    fn a_container_left_by_a_caught_throw_does_not_finish_for_another() {
        let object = || crate::object::js_object_alloc(0, 0) as usize;
        let (outer, left, next) = (object(), object(), object());
        let _run = InspectRun::begin(crate::value::js_nanbox_pointer(outer as i64));
        assert!(enter(outer).is_ok());
        let open = open_count();
        assert!(enter(left).is_ok());
        abandon_above(open);
        assert_eq!(enter(outer), Err("[Circular *1]".to_string()));
        assert!(enter(next).is_ok());
        assert_eq!(finish("next".to_string()), "next");
        assert_eq!(enter(left), Err("[Circular *2]".to_string()));
        assert_eq!(finish("outer".to_string()), "<ref *1> outer");
    }

    /// A catch inside what a later throw leaves does not change which
    /// containers the outer catch closes.
    #[test]
    fn a_nested_caught_throw_leaves_the_outer_containers_in_place() {
        let object = || crate::object::js_object_alloc(0, 0) as usize;
        let (outer, middle, inner) = (object(), object(), object());
        let _run = InspectRun::begin(crate::value::js_nanbox_pointer(outer as i64));
        assert!(enter(outer).is_ok());
        let outer_open = open_count();
        assert!(enter(middle).is_ok());
        let middle_open = open_count();
        assert!(enter(inner).is_ok());
        abandon_above(middle_open);
        abandon_above(outer_open);
        assert_eq!(open_containers(), [1]);
        assert_eq!(enter(inner), Err("[Circular *1]".to_string()));
        assert_eq!(enter(middle), Err("[Circular *2]".to_string()));
        assert_eq!(enter(outer), Err("[Circular *3]".to_string()));
        assert_eq!(finish("outer".to_string()), "<ref *3> outer");
    }

    /// The container that caught a throw stays open for later visits, in place of
    /// the one the throw left.
    #[test]
    fn a_container_that_caught_a_throw_is_still_seen_after_it_finished() {
        let object = || crate::object::js_object_alloc(0, 0) as usize;
        let (root, outer, left) = (object(), object(), object());
        let _run = InspectRun::begin(crate::value::js_nanbox_pointer(root as i64));
        assert!(enter(root).is_ok());
        assert!(enter(outer).is_ok());
        let open = open_count();
        assert!(enter(left).is_ok());
        abandon_above(open);
        assert_eq!(finish("outer".to_string()), "outer");
        assert_eq!(enter(outer), Err("[Circular *1]".to_string()));
        assert!(enter(left).is_ok());
        assert_eq!(finish("left".to_string()), "left");
        assert_eq!(finish("root".to_string()), "root");
    }

    /// A throw between the mark of an Error without properties and its finish
    /// takes the mark along.
    #[test]
    fn a_caught_throw_leaves_no_mark_for_the_next_finish() {
        let object = || crate::object::js_object_alloc(0, 0) as usize;
        let (outer, left) = (object(), object());
        let _run = InspectRun::begin(crate::value::js_nanbox_pointer(outer as i64));
        assert!(enter(outer).is_ok());
        let open = open_count();
        assert!(enter(left).is_ok());
        finish_without_reference();
        abandon_above(open);
        assert_eq!(enter(outer), Err("[Circular *1]".to_string()));
        assert_eq!(finish("outer".to_string()), "<ref *1> outer");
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
