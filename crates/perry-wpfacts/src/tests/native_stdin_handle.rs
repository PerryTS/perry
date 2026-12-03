use super::*;
use crate::model::prim;

#[test]
fn stdin_lifecycle_returns_the_interface_handle() {
    let pf = facts(
        r#"
class Box { v: any = 0; }
const seen = new Box();
seen.v = process.stdin.pause();
seen.v = process.stdin.ref();
seen.v = process.stdin.setRawMode(false);
seen.v = process.stdin.removeListener("data", () => {});
"#,
    );
    let value = &field(tmpl(&pf, "Box"), "v").kind;
    assert!(!value.top && value.builtin_objs == 1, "{value:?}");
    assert_eq!(value.prims & !prim::NUM, prim::UNDEF, "{value:?}");
}

#[test]
fn handle_constructor_has_the_realm_object_and_open_dispatch_result() {
    let pf = facts(
        r#"
class Box { v: any = 0; }
const seen = new Box();
const handle: any = process.stdin.pause();
seen.v = handle.constructor;
"#,
    );
    let value = &field(tmpl(&pf, "Box"), "v").kind;
    assert!(value.top && value.builtin_objs > 0, "{value:?}");
}

#[test]
fn only_a_constructor_read_gets_the_shared_object_from_handle_dispatch() {
    use crate::model::{BuiltinNs, Key, TokKind, TOP};
    let mut m = copy_solver_model();
    let handle = m.tok(TokKind::Builtin(BuiltinNs::ReadlineStdinHandle));
    let other = Key::Named(m.atom("anotherKey"));
    let constructor = Key::Named(m.atom("constructor"));
    let a = m.node_l("other property");
    let b = m.node_l("constructor property");
    crate::builtins::tok_load(&mut m, handle, other, a);
    crate::builtins::tok_load(&mut m, handle, constructor, b);
    let stub = m
        .unresolved_namespace
        .expect("constructor can return the realm object");
    assert!(!m.nodes[a as usize].pts.to_sorted().contains(&stub));
    let values = m.nodes[b as usize].pts.to_sorted();
    assert!(values.contains(&stub) && values.contains(&TOP));
    assert_ne!(stub, handle);
    let shared = m
        .named_shared(stub)
        .expect("realm identity crosses a unit boundary");
    let mut next = copy_solver_model();
    let imported = next.shared_tok(&shared);
    assert_eq!(next.unresolved_namespace, Some(imported));
}

#[test]
fn a_store_through_one_handle_constructor_reaches_a_second_read() {
    let pf = facts(
        r#"
class Marker { n = 20; }
class Box { v: any = 0; }
const seen = new Box();
const first: any = process.stdin.pause();
const alias: any = process.stdin.ref();
const marker = new Marker();
first.constructor.ordinaryMarker = marker;
seen.v = alias.constructor.ordinaryMarker;
"#,
    );
    let value = &field(tmpl(&pf, "Box"), "v").kind;
    assert!(
        value.top || value.objs.contains(&tmpl(&pf, "Marker").display),
        "{value:?}"
    );
    let marker_sites: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "ordinaryMarker")
        .collect();
    assert_eq!(marker_sites.len(), 2);
    assert_eq!(
        marker_sites.iter().filter(|s| s.access.is_store()).count(),
        1
    );
    // An escaped marker can be subsumed by TOP. Both halves of the alias
    // must independently retain the concrete realm object as a receiver.
    for site in marker_sites {
        assert!(
            site.receivers
                .iter()
                .any(|r| r == "obj:unresolved namespace"),
            "{:?}",
            site.receivers
        );
    }
}
