//! A for-of over a source annotated `Map` or `Set` reads the entries itself
//! only for a collection that keeps its intrinsic iteration
//! (`collectionWalkIterator`): the loop variable holds what an own iterator
//! yields, and what that iterator writes is seen after the step. An
//! untouched collection adds nothing to its element.

use super::value_kinds::kinds;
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
        ("Map<any, any>", "Map<any, any>([[1, 2]])", "[x]", "[\"own\"]"),
        ("Map<any, any>", "Map<any, any>([[1, 2]])", "[, x]", "[3, \"own\"]"),
    ] {
        let s = src(ty, init, head, item, true);
        let k = kinds(&s, ".v");
        assert_ne!(k & K::STRING, 0, "{k:#x}\n{s}");
        let k = kinds(&s, ".f");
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
        let k = kinds(&s, ".v");
        assert_eq!(k & (K::STRING | K::OBJECTS), 0, "{k:#x}\n{s}");
    }
}
