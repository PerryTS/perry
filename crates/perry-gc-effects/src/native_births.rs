//! Which exported symbols can create a native payload cell
//! (`Entry::births_native`), from the call graph.
//!
//! The release of a FOREIGN native payload runs only at a point with no
//! runtime frame that holds state (R-RELEASE-FREE, `native_handle.rs`). A loop
//! that creates such cells needs one such point per turn. Two places have it:
//! the runtime's call of a native function VALUE (`gc::value_call_point`), and
//! compiled code directly before it calls a symbol of this set by name.
//!
//! The set is the backward closure, over direct calls, of the functions that
//! create a cell. It stops at the ladder of a function-value call, whose first
//! statement is the point: what calls it is served by it. A call through a pointer enters a JS
//! function value, which is the first place.
use crate::graph::{Classification, Graph};
use anyhow::{Result, bail};

/// The one function that allocates a native cell (`#[inline(never)]` there: an
/// inlined birth would leave its callers without a mark).
const BIRTH: &str = "perry_runtime::native_handle::native_handle_new";
/// The ladder a call of a native function value goes down.
const LADDER: &str = "perry_runtime::closure::dispatch::calln::";
/// The point its functions run first.
const POINT: &str = "perry_runtime::gc::policy::safepoint::serve_foreign_at_value_call";

/// The start-up entry compiled programs call by this name: an archive that
/// defines it holds the runtime, and then the functions above must be there.
const RUNTIME_ENTRY: &str = "js_gc_init";

/// The functions named `name`: a missing one is an error, never "no births".
fn nodes_of(g: &Graph, name: &str) -> Result<Vec<usize>> {
    let found: Vec<usize> = (0..g.nodes.len())
        .filter(|&i| g.spellings(i).iter().any(|s| named(s, name)))
        .collect();
    if found.is_empty() {
        bail!(
            "native_births: no function of the archives is named {name}. It was renamed or \
             inlined away: keep it `#[inline(never)]` and named here"
        );
    }
    Ok(found)
}

/// `spelling` is `name`, with or without a legacy hash (`::h0123456789abcdef`).
fn named(spelling: &str, name: &str) -> bool {
    spelling
        .strip_prefix(name)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with("::h"))
}

pub(crate) fn mark(g: &Graph, res: &mut Classification) -> Result<()> {
    // Archives without the runtime (the analyzer's fixtures, some of which hold
    // a function or two named like the runtime's) make no cell.
    let runtime = |i| g.spellings(i).iter().any(|s| *s == RUNTIME_ENTRY);
    if !(0..g.nodes.len()).any(runtime) {
        return Ok(());
    }
    let mut stop = vec![false; g.nodes.len()];
    for point in nodes_of(g, POINT)? {
        stop[point] = true;
        for &caller in &g.pred[point] {
            stop[caller] = g
                .spellings(caller)
                .iter()
                .any(|s| s.starts_with(LADDER) || s.starts_with("js_closure_call"));
        }
    }
    let mut reaches = vec![false; g.nodes.len()];
    let mut queue = nodes_of(g, BIRTH)?;
    for &i in &queue {
        reaches[i] = true;
    }
    while let Some(i) = queue.pop() {
        for &caller in &g.pred[i] {
            if !reaches[caller] && !stop[caller] {
                reaches[caller] = true;
                queue.push(caller);
            }
        }
    }
    for (name, row) in &mut res.table {
        row.births_native = res
            .defs
            .get(name)
            .is_some_and(|defs| defs.iter().any(|&d| reaches[d]));
    }
    Ok(())
}

#[cfg(test)]
#[path = "native_births_tests.rs"]
mod tests;
