use super::*;
use crate::graph::Node;
use crate::table::{Class, Entry, ThrowClass};

const RUST_PAYLOAD: &str = "perry_runtime::native_handle::native_handle_new_rust_payload";
const CALL1: &str = "perry_runtime::closure::dispatch::calln::slow_call1";

/// A graph of functions in the runtime's object, and its table of `js_` rows.
fn archive(functions: &[(&str, &[&str])]) -> (Graph, Classification) {
    let nodes: Vec<Node> = functions
        .iter()
        .map(|(name, calls)| {
            let mut n = Node::new(
                "runtime.perry_runtime.hash.rcgu.o".into(),
                ".text".into(),
                0,
                crate::instructions::Format::Elf,
            );
            n.names.push((*name).into());
            n.calls.extend(calls.iter().map(|c| (*c).to_string()));
            n
        })
        .collect();
    let globals = nodes
        .iter()
        .map(|n| (n.obj.clone(), n.names[0].clone()))
        .collect();
    let g = Graph::new(nodes, globals, Vec::new()).unwrap();
    let mut res = Classification::default();
    for (i, (name, _)) in functions.iter().enumerate() {
        if name.starts_with("js_") {
            res.defs.insert((*name).into(), vec![i]);
            let row = Entry {
                class: Class::Reenters,
                throws: true,
                throw_class: ThrowClass::Open,
                passes: Default::default(),
                births_native: false,
            };
            res.table.insert((*name).into(), row);
        }
    }
    (g, res)
}

const RUNTIME: &[(&str, &[&str])] = &[
    (RUNTIME_ENTRY, &[]),
    (BIRTH, &[]),
    (POINT, &[]),
    (RUST_PAYLOAD, &[BIRTH]),
    (CALL1, &[POINT, "js_make"]),
    ("js_make", &[RUST_PAYLOAD]),
    ("js_call", &[CALL1]),
    ("js_plain", &[]),
];

#[test]
fn a_caller_of_the_birth_is_marked_and_the_ladder_stops_it() {
    let (g, mut res) = archive(RUNTIME);
    mark(&g, &mut res).unwrap();
    assert!(res.table["js_make"].births_native);
    assert!(!res.table["js_call"].births_native);
    assert!(!res.table["js_plain"].births_native);
}

/// The birth inlined into its callers, whose names only share its prefix, or
/// the ladder's point gone: the table would say "no births" of a symbol that
/// has one, so there is no table.
#[test]
fn an_archive_without_a_marker_function_has_no_table() {
    for gone in [BIRTH, POINT] {
        let rest: Vec<_> = RUNTIME.iter().copied().filter(|f| f.0 != gone).collect();
        let (g, mut res) = archive(&rest);
        let error = mark(&g, &mut res).unwrap_err().to_string();
        assert!(error.contains(gone), "{error}");
    }
}

/// The analyzer's own fixtures name functions like the runtime's without
/// holding the runtime: no markers are asked of them, and no row is marked.
#[test]
fn an_archive_without_the_runtime_entry_needs_no_marker_function() {
    let rest: Vec<_> = RUNTIME
        .iter()
        .copied()
        .filter(|f| f.0 != RUNTIME_ENTRY && f.0 != POINT)
        .collect();
    let (g, mut res) = archive(&rest);
    mark(&g, &mut res).unwrap();
    assert!(!res.table["js_make"].births_native);
}
