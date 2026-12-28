//! What a for-of over a Map or a Set gives its loop variable: the items of the
//! iterator that its `@@iterator` returns, and no member of its prototype
//! chain. A collection is not its own iterator (`Cons::IterSelf`), so every
//! item comes from a step of that iterator.

use super::value_kinds::kinds;
use perry_hir::ValueKinds as K;

/// A loop with the binding `head` over `c` and the view it calls, where
/// `init` makes `c` and `setup` changes it. `r.v` reads the binding `x`.
fn src(ty: &str, init: &str, setup: &str, head: &str, view: &str) -> String {
    format!(
        "function mk(): any {{ const c: any = {init}; {setup} return c; }}\n\
         function run(c: {ty}) {{ for (const {head} of c{view}) {{ const r = {{ v: x }}; console.log(r.v); }} }}\n\
         run(mk());\n"
    )
}

/// The binding of the loop may hold the string that only its item has.
fn assert_item_arrives(src: &str) {
    let k = kinds(src, "v");
    assert_ne!(k & K::STRING, 0, "{k:#x}\n{src}");
}

#[test]
fn an_item_of_a_collection_reaches_the_loop_variable() {
    const SET: &str = "new Set<any>([\"item\"])";
    const KEY: &str = "new Map<any, any>([[\"item\", 2]])";
    const VALUE: &str = "new Map<any, any>([[1, \"item\"]])";
    for (ty, init, head, view) in [
        ("Set<any>", SET, "x", ""),
        ("Set<any>", SET, "x", ".keys()"),
        ("Set<any>", SET, "x", ".values()"),
        ("Set<any>", SET, "[x]", ".entries()"),
        ("Set<any>", SET, "[, x]", ".entries()"),
        ("Map<any, any>", KEY, "[x]", ""),
        ("Map<any, any>", VALUE, "[, x]", ""),
        ("Map<any, any>", KEY, "x", ".keys()"),
        ("Map<any, any>", VALUE, "x", ".values()"),
        ("Map<any, any>", KEY, "[x]", ".entries()"),
        ("Map<any, any>", VALUE, "[, x]", ".entries()"),
    ] {
        assert_item_arrives(&src(ty, init, "", head, view));
        assert_item_arrives(&src("any", init, "", head, view));
    }
}

#[test]
fn an_item_of_an_own_iterator_reaches_the_loop_variable() {
    const NEXT: &str = "let n = 0; const next = (): any => \
         n++ ? { done: true, value: undefined } : { done: false, value: ITEM };";
    for (ty, init) in [
        ("Set<any>", "new Set<any>([1])"),
        ("Map<any, any>", "new Map<any, any>([[1, 2]])"),
    ] {
        for (head, item) in [
            ("x", "\"item\""),
            ("[x]", "[\"item\"]"),
            ("[, x]", "[3, \"item\"]"),
        ] {
            let next = NEXT.replace("ITEM", item);
            let other = format!(
                "{next} Object.defineProperty(c, Symbol.iterator, {{ value: () => ({{ next }}) }});"
            );
            // The collection is the iterator that its `@@iterator` returns.
            let itself = format!(
                "{next} c.next = next; \
                 Object.defineProperty(c, Symbol.iterator, {{ value: () => c }});"
            );
            for setup in [other, itself] {
                assert_item_arrives(&src(ty, init, &setup, head, ""));
                assert_item_arrives(&src("any", init, &setup, head, ""));
            }
        }
    }
}

#[test]
fn an_item_of_a_subclass_reaches_the_loop_variable() {
    for (ty, class, args, head) in [
        ("Set<any>", "extends Set<any> {}", "[\"item\"]", "x"),
        (
            "Map<any, any>",
            "extends Map<any, any> {}",
            "[[\"item\", 2]]",
            "[x]",
        ),
        (
            "Map<any, any>",
            "extends Map<any, any> {}",
            "[[1, \"item\"]]",
            "[, x]",
        ),
        (
            "Set<any>",
            "extends Set<any> { *[Symbol.iterator](): any { yield \"item\"; } }",
            "[1]",
            "x",
        ),
        (
            "Map<any, any>",
            "extends Map<any, any> { *[Symbol.iterator](): any { yield [\"item\"]; } }",
            "[[1, 2]]",
            "[x]",
        ),
    ] {
        for ty in [ty, "any"] {
            let body = src(ty, &format!("new S({args})"), "", head, "");
            assert_item_arrives(&format!("class S {class}\n{body}"));
        }
    }
}

/// A function stored on the prototype under a key that nobody knows is no item.
#[test]
fn a_loop_over_a_collection_reads_no_member_of_its_prototype() {
    let mut wrong = Vec::new();
    for (ty, init, holder, head) in [
        ("Set<any>", "new Set<any>([1])", "Set", "x"),
        ("Map<any, any>", "new Map<any, any>([[1, 2]])", "Map", "[x]"),
        (
            "Map<any, any>",
            "new Map<any, any>([[1, 2]])",
            "Map",
            "[, x]",
        ),
    ] {
        let store = format!("({holder}.prototype as any)[String(Math.random())] = Math.max;");
        for ty in [ty, "any"] {
            for before in ["", store.as_str()] {
                let s = format!("{before}\n{}", src(ty, init, "", head, ""));
                let k = kinds(&s, "v");
                if k & (K::STRING | K::OBJECTS) != 0 {
                    wrong.push(format!("{k:#x}\n{s}"));
                }
            }
        }
    }
    if !wrong.is_empty() {
        print_how_values_arrive();
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// How each value reaches the loop variable, for a Map, a Set and an Array of
/// the same item under the same store.
fn print_how_values_arrive() {
    let store = "(Map.prototype as any)[String(Math.random())] = Math.max;";
    for (ty, init) in [
        ("Map<any, any>", "new Map<any, any>([[1, 2]])"),
        ("Set<any>", "new Set<any>([[1, 2]])"),
        ("any[]", "[[1, 2]]"),
    ] {
        for head in ["x", "[x]", "[, x]"] {
            let s = format!("{store}\n{}", src(ty, init, "", head, ""));
            eprintln!("=== const {head} of {ty}");
            let k = crate::provenance::with_env(
                &[("PERRY_FACTS_WHY", "1"), ("PERRY_FACTS_WHY_VALUE", "v")],
                || kinds(&s, "v"),
            );
            eprintln!("=== kinds {k:#x}");
        }
    }
}
