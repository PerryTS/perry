//! A for-of over a source annotated `Map` or `Set` reads the entries itself
//! only for a collection that keeps its intrinsic iteration
//! (`collectionWalkIterator`): the loop variable holds what an own iterator
//! yields, and what that iterator writes is seen after the step. An
//! untouched collection adds nothing to its element.

use super::value_kinds::kinds;
use super::*;
use perry_hir::ValueKinds as K;

const YIELD_ONE: &str = "function () { let n = 0; return { next(): any {
    o.f = \"written\";
    return n++ ? { done: true, value: undefined } : { done: false, value: ITEM }; } }; }";

fn src(ty: &str, init: &str, head: &str, item: &str, own: bool) -> String {
    let own = if own {
        format!(
            "Object.defineProperty(c, Symbol.iterator, {{ value: {} }});",
            YIELD_ONE.replace("ITEM", item)
        )
    } else {
        String::new()
    };
    format!(
        "const o: any = {{ f: 1 }};\nfunction mk(): {ty} {{ const c: {ty} = new {init}; {own} return c; }}\n\
         function run(c: {ty}) {{ for (const {head} of c) {{ const r = {{ v: x }}; console.log(r.v, o.f); }} }}\nrun(mk());\n"
    )
}

#[test]
fn an_own_iterators_values_reach_the_loop_variable() {
    for (ty, init, head, item) in [
        ("Set<any>", "Set<any>([1])", "x", "\"own\""),
        ("Map<any, any>", "Map<any, any>([[1, 2]])", "x", "\"own\""),
        (
            "Map<any, any>",
            "Map<any, any>([[1, 2]])",
            "[x]",
            "[\"own\"]",
        ),
        (
            "Map<any, any>",
            "Map<any, any>([[1, 2]])",
            "[, x]",
            "[3, \"own\"]",
        ),
    ] {
        let s = src(ty, init, head, item, true);
        let k = kinds(&s, "v");
        assert_ne!(k & K::STRING, 0, "{k:#x}\n{s}");
        let k = kinds(&s, "f");
        assert_ne!(k & K::STRING, 0, "a write of `next`: {k:#x}\n{s}");
    }
}

#[test]
fn an_untouched_collection_gives_its_elements_only() {
    for (ty, init, head) in [
        ("Set<any>", "Set<any>([1])", "x"),
        ("Map<any, any>", "Map<any, any>([[1, 2]])", "[x]"),
        ("Map<any, any>", "Map<any, any>([[1, 2]])", "[, x]"),
    ] {
        let s = src(ty, init, head, "0", false);
        let k = kinds(&s, "v");
        assert_eq!(k & (K::STRING | K::OBJECTS), 0, "{k:#x}\n{s}");
    }
}

/// How many loops of `src` are proven to walk by index, and how many not.
fn walks(src: &str, sabotage: Option<&str>) -> (usize, usize) {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.sabotage = sabotage.map(str::to_owned);
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    (mb.collection_walks.len(), mb.collection_walks_open.len())
}

#[test]
fn only_a_loop_over_untouched_collections_walks_by_index() {
    let run = "declare function external(): any;\nfunction run(c: Set<any>) { for (const x of c) console.log(x); }\n";
    let own = "Object.defineProperty(s, Symbol.iterator, { value: function () { return [7][Symbol.iterator](); } });";
    for (rest, proven) in [
        ("run(new Set<any>([1]));", true),
        ("run(new Set<any>([1])); run(new Set<any>([2]));", true),
        ("const s = new Set<any>([1]); s.add(2); run(s);", true),
        // The runtime refuses a write that would change the iteration of a
        // builtin prototype: this one can only add another member.
        (
            "(Set.prototype as any)[external()] = Math.max; run(new Set<any>([1]));",
            true,
        ),
        // Another kind, no collection, nothing, an unknown value.
        (
            "run(new Set<any>([1])); run(new Map<any, any>() as any);",
            false,
        ),
        ("run(new Set<any>([1])); run([1] as any);", false),
        ("run(new Set<any>([1])); run(undefined as any);", false),
        (
            "run(new Set<any>([1])); run(JSON.parse(process.argv[2]));",
            false,
        ),
        (
            "class S extends Set<any> { *[Symbol.iterator](): any { yield 7; } } run(new S());",
            false,
        ),
        // Its own iterator, or another prototype, whenever it is written.
        (
            &format!("const s = new Set<any>([1]); {own} run(s);"),
            false,
        ),
        (
            &format!("const s = new Set<any>([1]); run(s); {own} run(s);"),
            false,
        ),
        (
            "const s = new Set<any>([1]); Object.setPrototypeOf(s, null); run(s);",
            false,
        ),
        (
            "const s: any = new Set<any>([1]); s[external()] = 1; run(s);",
            false,
        ),
    ] {
        let src = format!("{run}{rest}\n");
        let want = (proven as usize, !proven as usize);
        assert_eq!(walks(&src, None), want, "{src}");
        assert_eq!(walks(&src, Some("collection-walk")), (1, 0), "{src}");
    }
}

/// A loop that calls a view keeps its question: a Map can own a `keys` of its
/// own, which the proof of its default iteration does not cover.
#[test]
fn a_map_loop_is_proven_and_its_views_ask() {
    let src = "const m: Map<string, number> = new Map<string, number>([[\"a\", 1]]);\n\
        for (const [k, v] of m) console.log(k, v);\n\
        for (const e of m) console.log(e);\n\
        for (const k of m.keys()) console.log(k);\n\
        for (const v of m.values()) console.log(v);\n";
    assert_eq!(walks(src, None), (2, 0));
}

/// The compiler inlines `finally` blocks into the returns before the facts
/// are read: a proven loop with an early exit is still the index loop alone.
#[test]
fn a_proven_loop_with_a_return_is_rewritten_after_the_finally_pass() {
    for body in [
        "for (const x of c) { if (x) return x; console.log(x); }",
        "try { for (const x of c) { if (x) return x; } } finally { console.log(1); }",
        "o: for (const x of c) { for (;;) { if (x) continue o; break o; } }",
        "for (const x of c) { if (x) throw x; }",
    ] {
        let src = format!(
            "function run(c: Set<any>) {{ {body} return 0; }}\nconsole.log(run(new Set<any>([1])));\n"
        );
        let ast = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
        let mut hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
        perry_transform::inline_finally_into_returns(&mut hir);
        let cfg = FactsConfig::default();
        let proven = {
            let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
            let mb = pf.bindings_for("t.ts").expect("module bindings");
            mb.collection_walks
                .iter()
                .copied()
                .collect::<std::collections::BTreeSet<u32>>()
        };
        let taken = perry_hir::collection_walk::take_index_walks(&mut hir, &proven, false);
        assert_eq!((proven.len(), taken), (1, 1), "{src}");
        let text = format!("{hir:?}");
        for gone in ["collectionWalk", "iteratorStep", "iteratorClose"] {
            assert!(!text.contains(gone), "{gone} in:\n{src}\n{text}");
        }
    }
}
