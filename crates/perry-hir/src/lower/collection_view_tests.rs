//! Verdict tests for [`super::for_head::rewrite_collection_view_for_of`].
//!
//! These assert **which lowering a loop got**, not what it computes. The
//! iterator-object path is a correct fallback, so a test that only compared
//! program output would stay green if the fast path silently stopped
//! applying — CLAUDE.md's fourth way a gate can be unable to fail. Behaviour
//! is covered separately by the `.ts` semantics matrix
//! (`tests/parity/language/map/map-view-for-of.ts`, byte-compared against node).
//!
//! The verdict is read off the lowered HIR: the Map/Set index fast path emits
//! `MapEntryKeyAt` / `MapEntryValueAt` / `SetValueAt` reads, the generic
//! protocol path emits a `GetIterator`, and the materialising fallbacks emit
//! `MapEntries` / `SetValues`.

#![cfg(test)]

use crate::types::Type;
use crate::{Module, Stmt};
use perry_diagnostics::SourceCache;

fn lower(src: &str) -> Module {
    lower_with(src, false)
}

/// `scan`: install what the program replaces first, as the driver does.
fn lower_with(src: &str, scan: bool) -> Module {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = SourceCache::new();
            let parsed =
                perry_parser::parse_typescript_with_cache(&src, "collection_view.ts", &mut cache)
                    .expect("parse should succeed");
            if scan {
                let mut found = crate::patched_builtins::PatchedBuiltins::new();
                crate::patched_builtins::scan_module(&parsed.module, &mut found);
                crate::patched_builtins::set_patched_builtins(std::sync::Arc::new(found));
            }
            crate::lower_module(&parsed.module, "test", "collection_view.ts")
                .expect("lower should succeed")
        })
        .expect("spawn lower thread")
        .join()
        .expect("lower thread panicked")
}

/// Which lowering a `for-of` over a collection view received.
#[derive(Debug, PartialEq, Eq)]
enum Route {
    /// Delete-safe index walk over the flat entries buffer — allocation-free.
    IndexFastPath,
    /// `MapEntries` / `SetValues` materialisation — a snapshot, one Array.
    Materialised,
    /// Generic iterator protocol — a `{ value, done }` object per element.
    IteratorProtocol,
}

fn route_of(src: &str) -> Route {
    route_in(&lower(src))
}

fn route_in(module: &Module) -> Route {
    let hir = format!("{module:?}");
    let indexed = hir.contains("MapEntryKeyAt")
        || hir.contains("MapEntryValueAt")
        || hir.contains("SetValueAt");
    let materialised = hir.contains("MapEntries") || hir.contains("SetValues");
    // `GetIterator` is what the lazy protocol path installs; the fast paths
    // never emit one.
    if hir.contains("GetIterator") {
        return Route::IteratorProtocol;
    }
    if indexed {
        Route::IndexFastPath
    } else if materialised {
        Route::Materialised
    } else {
        panic!("no recognizable for-of route in lowered HIR for:\n{hir}");
    }
}

// A reified global constructor is dynamically replaceable; the annotation
// supplies the static Map/Set receiver proof this lowering test exercises.
const MAP_DECL: &str =
    "const m: Map<string, number> = new Map<string, number>();\nm.set(\"a\", 1);\n";
const SET_DECL: &str = "const s: Set<number> = new Set<number>();\ns.add(1);\n";

fn map_src(loop_src: &str) -> String {
    format!("{MAP_DECL}{loop_src}")
}

fn set_src(loop_src: &str) -> String {
    format!("{SET_DECL}{loop_src}")
}

/// The shapes the rewrite exists for. Each must reach the index fast path —
/// the same route `for (const [k, v] of m)` already had.
#[test]
fn map_and_set_views_reach_the_index_fast_path() {
    for loop_src in [
        "for (const v of m.values()) { console.log(v); }",
        "for (const k of m.keys()) { console.log(k); }",
        "for (const [k, v] of m.entries()) { console.log(k, v); }",
        "for (const [k] of m.entries()) { console.log(k); }",
        "for (const [, v] of m.entries()) { console.log(v); }",
        "for (let v of m.values()) { console.log(v); }",
        // Single-ident heads bind one fresh `[k, v]` pair per step. Both
        // spellings are the same iteration; before this they were a
        // `MapEntries` SNAPSHOT and did not observe the body's own mutations.
        "for (const e of m) { console.log(e); }",
        "for (const e of m.entries()) { console.log(e); }",
        // the pre-existing destructured direct form, as the control
        "for (const [k, v] of m) { console.log(k, v); }",
    ] {
        assert_eq!(
            route_of(&map_src(loop_src)),
            Route::IndexFastPath,
            "map loop should take the index fast path: {loop_src}"
        );
    }
    for loop_src in [
        "for (const x of s.values()) { console.log(x); }",
        "for (const x of s.keys()) { console.log(x); }",
        "for (const x of s) { console.log(x); }",
    ] {
        assert_eq!(
            route_of(&set_src(loop_src)),
            Route::IndexFastPath,
            "set loop should take the index fast path: {loop_src}"
        );
    }
}

/// Shapes the rewrite must decline. Each is either not equivalent to the
/// direct form, or would land on a *materialising* fallback — trading the
/// iterator's live view for a snapshot, so a body that mutates the collection
/// would stop seeing its own writes.
#[test]
fn shapes_the_rewrite_must_decline_keep_the_lazy_iterator() {
    // `s.entries()` yields `[v, v]` pairs, which `for (… of s)` does not.
    assert_eq!(
        route_of(&set_src("for (const e of s.entries()) { console.log(e); }")),
        Route::IteratorProtocol,
        "Set entries() is not the direct Set iteration"
    );
    // A destructuring head over `values()` destructures the VALUE.
    assert_eq!(
        route_of(&map_src(
            "const mm = new Map<string, number[]>();\n\
             for (const [a, b] of mm.values()) { console.log(a, b); }"
        )),
        Route::IteratorProtocol,
        "values() with a destructuring head destructures the value"
    );
    // Nested patterns are not a shape the index fast path accepts.
    assert_eq!(
        route_of(&map_src(
            "for (const [[a], b] of m.entries()) { console.log(a, b); }"
        )),
        Route::IteratorProtocol,
        "nested destructuring is not an index-fast-path head"
    );
}

/// The receiver's static type is the gate. Without a `Map` / `Set` proof the
/// rewritten head means something else entirely, so an unproven receiver must
/// be left on whatever route it had.
#[test]
fn an_unproven_receiver_is_never_rewritten() {
    // A plain object with a `values()` method — rewriting would iterate the
    // object, not the method's result.
    let src = "const o = { values() { return [1, 2][Symbol.iterator](); } };\n\
               for (const v of o.values()) { console.log(v); }";
    assert_ne!(
        route_of(src),
        Route::IndexFastPath,
        "an object with a values() method is not a Map"
    );
    // A `Map` subclass types as `Type::Named`, never `Type::Generic`, so an
    // overriding `values()` is never bypassed.
    let src = "class MyMap extends Map<string, number> {}\n\
               const mm = new MyMap();\n\
               for (const v of mm.values()) { console.log(v); }";
    assert_ne!(
        route_of(src),
        Route::IndexFastPath,
        "a Map subclass may override values()"
    );
}

/// `for await` is left alone: the fast path emits no `Await` around the element
/// read, so rewriting onto it would drop the per-iteration await — measurably,
/// as a loop that stops draining microtasks until it is over.
///
/// Asserted on the rewrite's own footprint rather than through `route_of` —
/// the async desugar replaces the loop wholesale, so none of the three route
/// markers survives it either way.
#[test]
fn for_await_is_never_rewritten() {
    for loop_src in [
        // the view call — declined by `rewrite_collection_view_for_of`
        "for await (const v of m.values()) { console.log(v); }",
        // the direct single-ident head — declined by `allow_pair_head`
        "for await (const e of m) { console.log(e); }",
    ] {
        let hir = format!(
            "{:?}",
            lower(&format!(
                "async function f(m: Map<string, number>) {{\n{loop_src}\n}}\n\
                 f(new Map<string, number>());"
            ))
        );
        assert!(
            !hir.contains("MapEntryValueAt") && !hir.contains("MapEntryKeyAt"),
            "for await must not be routed onto the index fast path: {loop_src}"
        );
    }
}

/// The `allow_pair_head` gate is per-loop, not per-module: a synchronous
/// single-ident head in the same file still gets the pair fast path.
#[test]
fn a_sync_pair_head_beside_a_for_await_still_takes_the_fast_path() {
    let hir = format!(
        "{:?}",
        lower(
            "async function f(m: Map<string, number>) {\n\
             for await (const e of m) { console.log(e); }\n\
             for (const e2 of m) { console.log(e2); }\n\
             }\nf(new Map<string, number>());"
        )
    );
    assert!(
        hir.contains("MapEntryKeyAt"),
        "the synchronous loop should still reach the index fast path"
    );
}

/// Sabotage check: the route probe can distinguish the paths at all. If both
/// arms reported the same route the tests above would be vacuous.
#[test]
fn the_route_probe_actually_discriminates() {
    let fast = route_of(&map_src("for (const v of m.values()) { console.log(v); }"));
    let slow = route_of(&map_src(
        "for (const [[a], b] of m.entries()) { console.log(a, b); }",
    ));
    assert_eq!(fast, Route::IndexFastPath);
    assert_eq!(slow, Route::IteratorProtocol);
    assert_ne!(
        fast, slow,
        "route probe cannot tell the two lowerings apart"
    );
}

/// Function and method bodies use a separate statement lowerer from module
/// initializers.  Keep the Map fast path's K/V types when pre-defining the
/// destructured bindings there too: later expressions are lowered before the
/// synthetic binding statements are emitted, so an `Any` placeholder turns a
/// statically-known `Command[]#some` into dynamic property lookup and native
/// method dispatch for the whole lifetime of the loop body.
#[test]
fn method_map_destructuring_preserves_key_and_value_types() {
    fn binding_type(stmts: &[Stmt], wanted: &str) -> Option<Type> {
        for stmt in stmts {
            if let Stmt::Let { name, ty, .. } = stmt {
                if name == wanted {
                    return Some(ty.clone());
                }
            }
            let found = match stmt {
                Stmt::If {
                    then_branch,
                    else_branch,
                    ..
                } => binding_type(then_branch, wanted)
                    .or_else(|| else_branch.as_deref().and_then(|s| binding_type(s, wanted))),
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => binding_type(body, wanted),
                Stmt::For { init, body, .. } => init
                    .as_deref()
                    .and_then(|s| binding_type(std::slice::from_ref(s), wanted))
                    .or_else(|| binding_type(body, wanted)),
                Stmt::Try {
                    body,
                    catch,
                    finally,
                    ..
                } => binding_type(body, wanted)
                    .or_else(|| catch.as_ref().and_then(|c| binding_type(&c.body, wanted)))
                    .or_else(|| finally.as_deref().and_then(|s| binding_type(s, wanted))),
                Stmt::Switch { cases, .. } => cases
                    .iter()
                    .find_map(|case| binding_type(&case.body, wanted)),
                Stmt::Labeled { body, .. } => {
                    binding_type(std::slice::from_ref(body.as_ref()), wanted)
                }
                _ => None,
            };
            if found.is_some() {
                return found;
            }
        }
        None
    }

    let module = lower(
        r#"
        class Buffer {
            execute(entityCommands: Map<number, string[]>) {
                for (const [entityId, commands] of entityCommands) {
                    if (commands.some((command) => command === "destroy")) {
                        console.log(entityId);
                    }
                }
            }
        }
        "#,
    );
    let method = module
        .classes
        .iter()
        .find(|class| class.name == "Buffer")
        .and_then(|class| class.methods.iter().find(|method| method.name == "execute"))
        .expect("Buffer.execute should be lowered");

    assert_eq!(binding_type(&method.body, "entityId"), Some(Type::Number));
    assert_eq!(
        binding_type(&method.body, "commands"),
        Some(Type::Array(Box::new(Type::String)))
    );
    assert!(
        format!("{method:?}").contains("ArraySome"),
        "typed commands.some should use the specialized ArraySome HIR"
    );
}

/// A type annotation is no proof: every collection loop asks the value once
/// whether its entries may be read by index, and steps its iterator
/// otherwise, in one loop with one copy of the body.
#[test]
fn a_collection_loop_steps_an_own_iterator_in_the_same_loop() {
    let heads = [
        "const x",
        "const [x]",
        "const [, x]",
        "const [[x]]",
        "const { x }",
        "let x",
    ];
    let loops = heads.iter().flat_map(|h| {
        let body = "{ console.log(\"body\", x); }";
        [
            map_src(&format!("for ({h} of m) {body}")),
            set_src(&format!("for ({h} of s) {body}")),
        ]
    });
    for src in loops {
        for src in [src.clone(), format!("function f() {{ {src} }} f();")] {
            let hir = format!("{:?}", lower(&src));
            for (what, times) in [
                ("\"collectionWalkIterator\"", 1),
                ("name: \"__walk_next_", 1),
                ("\"body\"", 1),
            ] {
                assert_eq!(hir.matches(what).count(), times, "{what} in:\n{src}");
            }
            assert!(
                !hir.contains("MapEntries") && !hir.contains("SetValues"),
                "a snapshot in:\n{src}"
            );
        }
    }
}

/// A loop the facts prove is the index loop alone: no question, no iterator,
/// no close wrapper, and a Map's pair is a plain array literal. `check` keeps
/// the question as an assertion; an unproven loop is left as it is.
#[test]
fn a_proven_collection_loop_is_the_index_loop() {
    let heads = [
        "const x",
        "const [x]",
        "const [, x]",
        "const [[x]]",
        "const { x }",
    ];
    let bodies = [
        "{ console.log(x); }",
        "{ if (x) break; if (!x) continue; console.log(x); }",
    ];
    for (head, body) in heads.iter().flat_map(|h| bodies.map(|b| (h, b))) {
        for src in [
            map_src(&format!("for ({head} of m) {body}")),
            set_src(&format!("for ({head} of s) {body}")),
            map_src(&format!(
                "function f() {{ outer: for ({head} of m) {{ for (;;) {{ if (x) continue outer; return x; }} }} }} f();"
            )),
            map_src(&format!(
                "const f = () => {{ for ({head} of m) {body} }}; f();"
            )),
        ] {
            let asked = lower(&src);
            let text = format!("{asked:?}");
            assert!(text.contains("\"collectionWalkIterator\""), "{src}");
            let offsets = (1..=src.len() as u32 + 1).collect::<std::collections::BTreeSet<_>>();

            let mut other = lower(&src);
            let none = std::collections::BTreeSet::from([u32::MAX]);
            assert_eq!(
                crate::collection_walk::take_index_walks(&mut other, &none, false),
                0
            );
            let other = format!("{other:?}");
            assert_eq!(other.matches("\"collectionWalkIterator\"").count(), 1);

            let mut proven = lower(&src);
            assert_eq!(
                crate::collection_walk::take_index_walks(&mut proven, &offsets, false),
                1,
                "{src}"
            );
            let hir = format!("{proven:?}");
            // An array pattern over an item steps that item's iterator.
            let nested = head.contains("[[") || (src.contains("Set") && head.contains('['));
            let protocol = ["iteratorStep", "iteratorClose", "Try {"];
            let gone = ["collectionWalk", "arrayRecordForValue", "__walk_"];
            for gone in gone.iter().chain(protocol.iter().filter(|_| !nested)) {
                assert!(!hir.contains(gone), "{gone} in:\n{src}\n{hir}");
            }
            assert!(hir.contains("cursor_next"), "{src}");

            let mut checked = lower(&src);
            crate::collection_walk::take_index_walks(&mut checked, &offsets, true);
            let hir = format!("{checked:?}");
            assert_eq!(hir.matches("\"collectionWalkProven\"").count(), 1, "{src}");
            assert!(!hir.contains("__walk_"), "{src}");
        }
    }
}

/// `for (const e of m)` that only reads `e[0]` and `e[1]` makes no pair in
/// the collection's arm. Any other use of `e` keeps it: `e` itself, a method
/// call on it, a write, a closure that outlives the step.
#[test]
fn an_entry_read_by_slot_makes_no_pair() {
    let pair = |body: &str| {
        let src = map_src(&format!("for (const e of m) {{ {body} }}"));
        let mut module = lower(&src);
        let split = crate::collection_walk::read_pairs_by_slot(&mut module, |_| 90_000);
        let hir = format!("{module:?}");
        assert!(hir.contains("\"collectionWalkIterator\""), "{src}");
        assert_eq!(split, hir.contains("__walk_slot_") as usize, "{src}");
        (hir.contains("Array([MapEntryKeyAt"), hir)
    };
    for body in [
        "console.log(e[0] + e[1]);",
        "if (e[0]) { while (e[1]) console.log(e[1]); }",
        "m.delete(e[0]); console.log(e[1].x, e[1].y());",
    ] {
        let (made, hir) = pair(body);
        assert!(!made, "{body}\n{hir}");
    }
    // Both slots, or both names of a `[k, v]` head, under one test.
    let joined = |head: &str, body: &str| {
        let mut module = lower(&map_src(&format!("for (const {head} of m) {{ {body} }}")));
        crate::collection_walk::read_pairs_by_slot(&mut module, |_| 90_000);
        let hir = format!("{module:?}");
        assert_eq!(hir.matches("MapEntryValueAt").count(), 1, "{hir}");
        let value = hir.find("MapEntryValueAt").expect("a value read");
        value < hir.find("MapEntryKeyAt").expect("a key read")
    };
    assert!(joined("e", "console.log(e[0], e[1]);"));
    assert!(joined("[k, v]", "console.log(k, v);"));
    assert!(!joined("e", "console.log(e);"));
    let (_, one) = pair("console.log(e[1]);");
    assert!(!one.contains("MapEntryKeyAt"), "{one}");
    for body in [
        "console.log(e);",
        "console.log(e[0], e.length);",
        "console.log(e[0], e[2]);",
        "console.log((e as any)[0]());",
        "console.log(delete (e as any)[0]);",
        "e[0] = 1 as any; console.log(e[0]);",
        "setTimeout(() => console.log(e[0]), 1);",
        "function late() { return e[0]; } console.log(late, e[1]);",
        "console.log(m.size);",
    ] {
        let (made, hir) = pair(body);
        assert!(made, "{body}\n{hir}");
    }
}

/// The iterator of a loop that keeps its question may bring any value: its
/// bindings, and the locals typed by them, lose the types codegen would use
/// without asking the value. A type that is only a hint stays, and so do all
/// types of a proven loop.
#[test]
fn an_asked_loops_bindings_have_no_trusted_type() {
    const DECL: &str = "const s: Set<number[]> = new Set<number[]>();\n\
        const d: Map<string, Date> = new Map<string, Date>();\n\
        const n: Set<number> = new Set<number>();\n";
    fn types(list: &[Stmt], name: &str, out: &mut Vec<Type>) {
        for s in list {
            match s {
                Stmt::Let { name: n, ty, .. } if n == name => out.push(ty.clone()),
                Stmt::For { body, .. } => types(body, name, out),
                Stmt::Try { body, .. } => types(body, name, out),
                Stmt::If { then_branch, .. } => types(then_branch, name, out),
                _ => {}
            }
        }
    }
    for (src, name, loses) in [
        ("for (const x of s) { x[0] = 7; }", "x", true),
        ("for (const x of s) { const y = x; y[0] = 7; }", "y", true),
        (
            "for (const x of s) { const y = x ?? [1]; y[0] = 7; }",
            "y",
            true,
        ),
        (
            "for (const [k, x] of d) { console.log(k, x.getTime()); }",
            "x",
            true,
        ),
        ("for (const [k, x] of d) { console.log(k, x); }", "k", false),
        ("for (const x of n) { console.log(x + 1); }", "x", false),
        (
            "for (const x of s) { const y = [1, 2]; y[0] = x[0]; }",
            "y",
            false,
        ),
    ] {
        let src = format!("{DECL}{src}");
        let of = |module: &Module| {
            let mut out = Vec::new();
            types(&module.init, name, &mut out);
            assert_eq!(out.len(), 1, "{src}\n{module:?}");
            out.remove(0)
        };
        let mut asked = lower(&src);
        let typed = of(&asked);
        assert_ne!(typed, Type::Any, "{src}");
        crate::collection_walk::untrust_items(&mut asked);
        assert_eq!(of(&asked) == Type::Any, loses, "{src}");
        assert!(loses || of(&asked) == typed, "{src}");
        assert!(!format!("{asked:?}").contains("DateGetTime"), "{src}");

        let mut proven = lower(&src);
        let offsets = (1..=src.len() as u32 + 1).collect();
        crate::collection_walk::take_index_walks(&mut proven, &offsets, false);
        let before = format!("{proven:?}");
        assert_eq!(crate::collection_walk::untrust_items(&mut proven), 0);
        assert_eq!(format!("{proven:?}"), before, "{src}");
    }
}

/// A loop over a binding initialized with `new Map` / `new Set` and no
/// annotation walks it by index, unless the program replaces the constructor.
#[test]
fn an_unannotated_new_collection_is_walked_by_index() {
    const LOOPS: [&str; 9] = [
        "const m = new Map<string, number>(); for (const [k, v] of m) console.log(k, v);",
        "const m = new Map([['a', 1]]); function f() { for (const [, v] of m) console.log(v); }",
        "const m = new Map(); const f = () => { for (const v of m.values()) console.log(v); };",
        "class C { m = new Map<string, number>(); f() { for (const [k] of this.m) console.log(k); } }",
        "function f() { for (const [k] of m) console.log(k); } const m = new Map();",
        "let m = new Map(); function f() { for (const e of m.entries()) console.log(e); }",
        "const m: any = new Map(); for (const k of m.keys()) console.log(k);",
        "const m = new Set<number>(); for (const v of m) console.log(v);",
        "const m = new Set([1]); function f() { for (const v of m) console.log(v); }",
    ];
    for src in LOOPS {
        assert_eq!(route_of(src), Route::IndexFastPath, "{src}");
    }
    for write in [
        "class Other {} (globalThis as any).Map = Other;",
        "Object.defineProperty(globalThis, 'Map', { get() { return Object; } });",
    ] {
        for src in &LOOPS[..7] {
            let src = format!("{src}\n{write}");
            assert_eq!(
                route_in(&lower_with(&src, true)),
                Route::IteratorProtocol,
                "{src}"
            );
        }
    }
}

/// That is a hint to the loop and no type: a lookup keeps the route of a value
/// the whole-program facts prove, and a user's own `Map` is not one.
#[test]
fn an_unannotated_new_map_has_no_type() {
    let src = "const m = new Map<string, number>(); for (const e of m) console.log(e); m.get('a');";
    let module = lower(src);
    let ty = module.init.iter().find_map(|s| match s {
        Stmt::Let { name, ty, .. } if name == "m" => Some(ty),
        _ => None,
    });
    assert_eq!(ty, Some(&Type::Any), "{src}");
    assert!(!format!("{module:?}").contains("MapGet"), "{src}");
    for src in [
        "class Map { *[Symbol.iterator]() { yield 1; } } const m = new Map(); for (const v of m) console.log(v);",
        "function f(Map: any) { const m = new Map(); for (const v of m) console.log(v); }",
    ] {
        assert_ne!(route_of(src), Route::IndexFastPath, "{src}");
    }
}

/// The entries of an array and the views of a Map in a private field.
#[test]
fn array_entries_and_private_maps_are_walked_by_index() {
    for src in [
        "class A { #m = new Map(); f() { for (const v of this.#m.values()) { console.log(v); } } }",
        "const a: string[] = []; for (const [i, v] of a.entries()) { console.log(i, v); }",
        "function f(a: number[]) { for (const [, v] of a.entries()) { console.log(v); } }",
    ] {
        let hir = format!("{:?}", lower(src));
        assert!(hir.contains("\"collectionWalkIterator\""), "no walk: {src}");
    }
}
